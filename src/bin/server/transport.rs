use indev::{protocol, Packet, World};
use std::{
    io::{self, BufReader, Write},
    net::{IpAddr, Shutdown, TcpStream},
    sync::{
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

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
    fn write(&self, socket: &mut TcpStream) -> io::Result<()> {
        match self.encoded.get_or_init(|| self.encode()) {
            Ok(bytes) => socket.write_all(bytes),
            Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
        }
    }
}

enum Frame {
    Bytes(Vec<u8>),
    Level(Arc<Snapshot>),
}

pub struct Link {
    pub ip: IpAddr,
    pub since: Instant,
    pub closed: bool,
    read: Receiver<Packet>,
    write: SyncSender<Frame>,
    buffer: Vec<u8>,
    writer: JoinHandle<()>,
}

impl Link {
    pub fn accept(mut socket: TcpStream) -> io::Result<Self> {
        let ip = socket.peer_addr()?.ip();
        // Winsock inherits the listener's nonblocking mode. The packet
        // workers need blocking I/O with timeouts, including between packets.
        socket.set_nonblocking(false)?;
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(60)))?;
        socket.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut input = BufReader::new(socket.try_clone()?);
        let (read_tx, read) = mpsc::sync_channel(64);
        let (write, write_rx) = mpsc::sync_channel(32);
        let writer = thread::Builder::new()
            .name("indev-tx".into())
            .spawn(move || {
                for frame in write_rx {
                    let result = match frame {
                        Frame::Bytes(data) => socket.write_all(&data),
                        Frame::Level(snap) => snap.write(&mut socket),
                    };
                    if let Err(e) = result {
                        warn_log!("{ip} write error: {e}");
                        break;
                    }
                }
                let _ = socket.shutdown(Shutdown::Both);
            })?;
        thread::Builder::new()
            .name("indev-rx".into())
            .spawn(move || {
                while let Ok(packet) = Packet::read(&mut input) {
                    if read_tx.send(packet).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            ip,
            since: Instant::now(),
            closed: false,
            read,
            write,
            buffer: Vec::new(),
            writer,
        })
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
