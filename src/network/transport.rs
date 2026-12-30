use crate::Packet;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

// Neither the game loop nor Drop waits for network I/O or for a worker to exit.
// A slow renderer backpressures the reader; a stalled writer cannot consume
// unbounded memory or silently discard a movement or inventory transaction.
pub(super) struct Connection {
    socket: TcpStream,
    tx: SyncSender<Packet>,
    rx: Receiver<io::Result<Batch>>,
    buffered: VecDeque<Packet>,
    failure: Option<io::Error>,
}

fn dial(address: &str) -> io::Result<TcpStream> {
    let address = address.trim();
    let addr = if let Ok(ip) = address.parse::<IpAddr>() {
        SocketAddr::new(ip, 25565).to_string()
    } else if !address.contains(':') || address.ends_with(']') {
        format!("{address}:25565")
    } else {
        address.to_owned()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut error = io::ErrorKind::AddrNotAvailable.into();
    for endpoint in addr.to_socket_addrs()? {
        let timeout = deadline.saturating_duration_since(Instant::now());
        if timeout.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match TcpStream::connect_timeout(&endpoint, timeout) {
            Ok(stream) => return Ok(stream),
            Err(e) => error = e,
        }
    }
    Err(error)
}

// A dimension restore can follow the login map immediately. The Java server
// disconnects if its outgoing queue backs up past 1 MiB. Drain complete packets
// already in the TCP read buffer while the loader inflates/relights the lobby.
// Bound both wire bytes and packet count, and never wait to fill a batch.
struct Batch {
    first: Packet,
    rest: VecDeque<Packet>,
}

fn read_batch(reader: &mut BufReader<TcpStream>) -> io::Result<Batch> {
    let Some(&id) = reader.fill_buf()?.first() else {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Server closed the connection",
        ));
    };
    let first = Packet::read(reader).map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            io::Error::new(e.kind(), format!("Server closed during packet {id}"))
        } else {
            e
        }
    })?;
    if let Packet::Disconnect(reason) = first {
        return Err(io::Error::new(io::ErrorKind::ConnectionAborted, reason));
    }
    let mut rest = VecDeque::new();
    while rest.len() < 63 && !reader.buffer().is_empty() {
        let mut bytes = reader.buffer();
        // A split packet must be read from the socket next time. Leave
        // disconnects and errors there too, behind all preceding packets.
        let packet = match Packet::read(&mut bytes) {
            Ok(Packet::Disconnect(_)) | Err(_) => break,
            Ok(packet) => packet,
        };
        reader.consume(reader.buffer().len() - bytes.len());
        rest.push_back(packet);
    }
    Ok(Batch { first, rest })
}

fn receive(socket: TcpStream, incoming: SyncSender<io::Result<Batch>>) {
    let mut reader = BufReader::with_capacity(32 * 1024, socket);
    loop {
        let packet = match read_batch(&mut reader) {
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                Err(io::ErrorKind::TimedOut.into())
            }
            other => other,
        };
        let done = packet.is_err();
        if incoming.send(packet).is_err() || done {
            break;
        }
    }
}

fn transmit(writer: &mut BufWriter<TcpStream>, outgoing: Receiver<Packet>) -> io::Result<()> {
    while let Ok(packet) = outgoing.recv() {
        packet.write(writer)?;
        for packet in outgoing.try_iter().take(63) {
            packet.write(writer)?;
        }
        writer.flush()?;
    }
    Ok(())
}

impl Connection {
    pub(super) fn open(address: &str) -> io::Result<Self> {
        let socket = dial(address)?;
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(30)))?;
        socket.set_write_timeout(Some(Duration::from_secs(5)))?;
        let (incoming, rx) = mpsc::sync_channel(128);
        let (tx, outgoing) = mpsc::sync_channel(256);
        let mut writer = BufWriter::new(socket.try_clone()?);
        let reader = socket.try_clone()?;
        let errors = incoming.clone();
        thread::Builder::new()
            .name("indev-send".into())
            .spawn(move || {
                if let Err(e) = transmit(&mut writer, outgoing) {
                    let _ = errors.try_send(Err(e));
                }
                let _ = writer.get_ref().shutdown(Shutdown::Both);
            })?;
        thread::Builder::new()
            .name("indev-receive".into())
            .spawn(move || receive(reader, incoming))?;
        Ok(Self {
            socket,
            tx,
            rx,
            buffered: VecDeque::new(),
            failure: None,
        })
    }

    pub(super) fn send(&mut self, packet: Packet) {
        if self.failure.is_none() {
            if let Err(e) = self.tx.try_send(packet) {
                self.failure = Some(match e {
                    mpsc::TrySendError::Full(_) => {
                        io::Error::new(io::ErrorKind::TimedOut, "Network send queue full")
                    }
                    mpsc::TrySendError::Disconnected(_) => io::ErrorKind::BrokenPipe.into(),
                });
            }
        }
    }

    // Only the loading worker uses this blocking path. A total deadline protects
    // against peers that keep trickling individual bytes below SO_RCVTIMEO.
    pub(super) fn wait(&mut self, deadline: Instant) -> io::Result<Packet> {
        if let Some(e) = self.failure.take() {
            return Err(e);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Some(packet) = self.buffered.pop_front() {
            return Ok(packet);
        }
        let batch = self.rx.recv_timeout(remaining).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => {
                io::Error::new(io::ErrorKind::TimedOut, "Level transfer timed out")
            }
            mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::UnexpectedEof.into(),
        })??;
        self.buffered = batch.rest;
        Ok(batch.first)
    }

    pub(super) fn poll(&mut self) -> io::Result<Option<Packet>> {
        if let Some(e) = self.failure.take() {
            return Err(e);
        }
        if let Some(packet) = self.buffered.pop_front() {
            return Ok(Some(packet));
        }
        match self.rx.try_recv() {
            Ok(result) => {
                let batch = result?;
                self.buffered = batch.rest;
                Ok(Some(batch.first))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // Stop reads now, then let the writer flush the logout and close its
        // half as soon as the last sender (self.tx) is dropped.
        let how = if self
            .tx
            .try_send(Packet::Disconnect("Disconnected".into()))
            .is_ok()
        {
            Shutdown::Read
        } else {
            Shutdown::Both
        };
        let _ = self.socket.shutdown(how);
    }
}
