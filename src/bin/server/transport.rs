use indev::{protocol, Packet, World};
use std::{
    io::{self, BufReader, Read, Write},
    net::{IpAddr, Shutdown, TcpStream},
    sync::{
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[path = "websocket.rs"]
mod websocket;

// A world transfer is an ordered queue entry, not thousands of independent
// messages. Compression runs on a socket writer, never on the simulation thread.
// Concurrent logins at the same tick share the exact same immutable snapshot.
pub struct Snapshot {
    blocks: Vec<u8>,
    data: Vec<u8>,
    encoded: OnceLock<io::Result<Vec<u8>>>,
}

impl Snapshot {
    pub fn new(world: &World) -> Self {
        Self {
            blocks: world.blocks.clone(),
            data: world.data.clone(),
            encoded: OnceLock::new(),
        }
    }
    fn encode(&self) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        Packet::LevelInit.write(&mut bytes)?;
        for (src, packet) in [
            (&self.blocks, Packet::Blocks as fn(Vec<u8>, u8) -> Packet),
            (&self.data, Packet::Data),
        ] {
            let compressed = protocol::compress(src)?;
            let mut sent = 0;
            for chunk in compressed.chunks(1024) {
                sent += chunk.len();
                packet(chunk.to_vec(), (sent * 100 / compressed.len()) as u8).write(&mut bytes)?;
            }
        }
        Ok(bytes)
    }
    fn bytes(&self) -> io::Result<&[u8]> {
        match self.encoded.get_or_init(|| self.encode()) {
            Ok(bytes) => Ok(bytes),
            Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
        }
    }
}

enum Frame {
    Bytes(Vec<u8>),
    Level(Arc<Snapshot>),
}

impl Frame {
    fn bytes(&self) -> io::Result<&[u8]> {
        match self {
            Self::Bytes(data) => Ok(data),
            Self::Level(snap) => snap.bytes(),
        }
    }
}

enum Mode {
    Tcp,
    WebSocket(websocket::Output),
}

fn receive(mut input: impl Read, tx: SyncSender<Packet>) {
    while let Ok(packet) = Packet::read(&mut input) {
        if tx.send(packet).is_err() {
            break;
        }
    }
}

pub struct Link {
    pub ip: IpAddr,
    pub since: Instant,
    pub closed: bool,
    mode: Arc<OnceLock<Mode>>,
    read: Receiver<Packet>,
    write: SyncSender<Frame>,
    buffer: Vec<u8>,
    writer: JoinHandle<()>,
}

impl Link {
    pub fn accept(mut socket: TcpStream, origins: Arc<[String]>) -> io::Result<Self> {
        let ip = socket.peer_addr()?.ip();
        // Winsock inherits the listener's nonblocking mode. The packet
        // workers need blocking I/O with timeouts, including between packets.
        socket.set_nonblocking(false)?;
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(60)))?;
        socket.set_write_timeout(Some(Duration::from_secs(10)))?;
        let input = socket.try_clone()?;
        let mode = Arc::new(OnceLock::new());
        let output_mode = Arc::clone(&mode);
        let input_mode = Arc::clone(&mode);
        let (read_tx, read) = mpsc::sync_channel(64);
        let (write, write_rx) = mpsc::sync_channel::<Frame>(32);
        let writer = thread::Builder::new()
            .name("indev-tx".into())
            .spawn(move || {
                for frame in write_rx {
                    let result = match output_mode.get() {
                        Some(Mode::Tcp) => frame.bytes().and_then(|b| socket.write_all(b)),
                        Some(Mode::WebSocket(out)) => frame.bytes().and_then(|b| out.send(b)),
                        // Shutdown during protocol detection or HTTP upgrade.
                        None => break,
                    };
                    if let Err(e) = result {
                        warn_log!("{ip} write error: {e}");
                        break;
                    }
                }
                if let Some(Mode::WebSocket(out)) = output_mode.get() {
                    out.close();
                }
                let _ = socket.shutdown(Shutdown::Both);
            })?;
        thread::Builder::new()
            .name("indev-rx".into())
            .spawn(move || {
                // 'G' is not a protocol-8 opcode. Peek just one byte so a
                // fragmented HTTP request is still handled by tungstenite.
                let mut first = [0];
                if !matches!(input.peek(&mut first), Ok(1)) {
                    return;
                }
                if first[0] == b'G' {
                    if let Some(stream) = websocket::upgrade(input, &origins, input_mode) {
                        receive(stream, read_tx);
                    }
                } else {
                    let _ = input_mode.set(Mode::Tcp);
                    receive(BufReader::new(input), read_tx);
                }
            })?;
        Ok(Self {
            ip,
            since: Instant::now(),
            closed: false,
            mode,
            read,
            write,
            buffer: Vec::new(),
            writer,
        })
    }

    // A WebSocket's loopback peer may be a reverse proxy, not the player.
    pub fn is_local(&self) -> bool {
        self.ip.is_loopback() && matches!(self.mode.get(), Some(Mode::Tcp))
    }

    pub fn packet(&mut self) -> Option<Packet> {
        if self.closed {
            return None;
        }
        match self.read.try_recv() {
            Ok(p) => Some(p),
            Err(TryRecvError::Disconnected) => {
                self.closed = true;
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }
    pub fn send(&mut self, p: &Packet) {
        if self.closed {
            return;
        }
        if self.buffer.len() >= 2 * 1024 * 1024 {
            self.close("Too many updates");
            return;
        }
        let before = self.buffer.len();
        if let Err(e) = p.write(&mut self.buffer) {
            warn_log!("Packet encoding failed: {e}");
            self.buffer.truncate(before);
            self.close("Packet encoding failed");
        }
    }
    fn queue(&mut self, frame: Frame) {
        if self.write.try_send(frame).is_err() {
            self.closed = true;
        }
    }
    pub fn level(&mut self, level: Arc<Snapshot>) {
        self.flush();
        self.queue(Frame::Level(level));
    }
    pub fn flush(&mut self) {
        if !self.buffer.is_empty() {
            let buf = std::mem::take(&mut self.buffer);
            self.queue(Frame::Bytes(buf));
        }
    }
    pub fn close(&mut self, reason: &str) {
        if !self.closed {
            let _ = Packet::Disconnect(reason.into()).write(&mut self.buffer);
            self.closed = true;
        }
        self.flush();
    }
    pub fn finish(mut self) -> JoinHandle<()> {
        self.close("Server closed!");
        self.writer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tungstenite::{
        client::IntoClientRequest, http::header::ORIGIN, Error, HandshakeError, Message,
    };

    const ALLOWED: &str = "https://play.example";
    const TIMEOUT: Duration = Duration::from_secs(3);

    fn pair() -> (Link, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        let (socket, _) = listener.accept().unwrap();
        let link = Link::accept(socket, Arc::from([ALLOWED.to_owned()])).unwrap();
        (link, client)
    }

    #[test]
    fn rejects_missing_duplicate_and_lookalike_origins() {
        for origins in [&[][..], &[ALLOWED, ALLOWED], &["https://play.example.org"]] {
            let (_link, client) = pair();
            let mut request = "ws://localhost/".into_client_request().unwrap();
            for origin in origins {
                request
                    .headers_mut()
                    .append(ORIGIN, origin.parse().unwrap());
            }
            assert!(matches!(
                tungstenite::client(request, client),
                Err(HandshakeError::Failure(Error::Http(reply))) if reply.status() == 403
            ));
        }
    }

    #[test]
    fn websocket_packet_can_span_a_ping_and_share_a_message() {
        let (mut link, client) = pair();
        let mut request = "ws://localhost/".into_client_request().unwrap();
        request
            .headers_mut()
            .insert(ORIGIN, ALLOWED.parse().unwrap());
        let (mut ws, _) = tungstenite::client(request, client).unwrap();
        let chat = Packet::Chat("hello".into());
        let mut data = Vec::new();
        chat.write(&mut data).unwrap();
        Packet::KeepAlive.write(&mut data).unwrap();
        let rest = data.split_off(2);
        ws.send(Message::binary(data)).unwrap();
        ws.send(Message::Ping(b"ping".as_slice().into())).unwrap();
        assert_eq!(ws.read().unwrap(), Message::Pong(b"ping".as_slice().into()));
        ws.send(Message::binary(rest)).unwrap();
        assert_eq!(link.read.recv_timeout(TIMEOUT).unwrap(), chat);
        assert_eq!(link.read.recv_timeout(TIMEOUT).unwrap(), Packet::KeepAlive);
        assert!(!link.is_local());
        link.send(&Packet::KeepAlive);
        link.flush();
        assert_eq!(ws.read().unwrap(), Message::binary(vec![1]));
        ws.close(None).unwrap();
        assert_eq!(ws.read().unwrap(), Message::Close(None));
    }

    #[test]
    fn native_loopback_keeps_first_opcode_and_local_operator_policy() {
        let (link, mut client) = pair();
        Packet::KeepAlive.write(&mut client).unwrap();
        assert_eq!(link.read.recv_timeout(TIMEOUT).unwrap(), Packet::KeepAlive);
        assert!(link.is_local());
    }
}
