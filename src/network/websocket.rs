//! Miniquad polls the login future once per animation frame. The JS side owns
//! each socket and buffers binary chunks, not individual game packets.
use super::invalid;
use crate::Packet;
use std::future::poll_fn;
use std::io;
use std::task::Poll;
use std::time::Duration;

#[link(wasm_import_module = "env")]
extern "C" {
    fn indev_clock_ms() -> f64;
    fn indev_ws_open(address: *const u8, len: usize) -> u32;
    fn indev_ws_status(id: u32) -> i32;
    fn indev_ws_read(id: u32, dst: *mut u8, capacity: usize) -> i32;
    fn indev_ws_error(id: u32, dst: *mut u8, capacity: usize) -> usize;
    fn indev_ws_send(id: u32, src: *const u8, len: usize);
    fn indev_ws_close(id: u32);
}

pub(super) type Instant = Duration;
pub(super) fn now() -> Instant {
    Duration::from_secs_f64(unsafe { indev_clock_ms() } / 1000.)
}

pub(super) struct Connection {
    id: u32,
    input: Vec<u8>,
    start: usize,
    output: Vec<u8>,
    failure: Option<io::Error>,
    budget: usize,
}

impl super::Client {
    // Bind browser audio to this specific connection, never to the most recently opened one.
    pub fn websocket_id(&self) -> u32 {
        self.conn.id
    }
}

impl Connection {
    pub(super) async fn open(address: &str) -> io::Result<Self> {
        let conn = Self {
            id: unsafe { indev_ws_open(address.as_ptr(), address.len()) },
            input: Vec::new(),
            start: 0,
            output: Vec::new(),
            failure: None,
            budget: 512,
        };
        let deadline = now() + Duration::from_secs(10);
        poll_fn(|_| match unsafe { indev_ws_status(conn.id) } {
            1 => Poll::Ready(Ok(())),
            0 if now() < deadline => Poll::Pending,
            0 => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "WebSocket connection timed out",
            ))),
            _ => Poll::Ready(Err(conn.error())),
        })
        .await?;
        Ok(conn)
    }

    fn error(&self) -> io::Error {
        let mut bytes = [0; 512];
        let n = unsafe { indev_ws_error(self.id, bytes.as_mut_ptr(), bytes.len()) };
        io::Error::new(
            io::ErrorKind::ConnectionAborted,
            String::from_utf8_lossy(&bytes[..n]).into_owned(),
        )
    }

    pub(super) fn send(&mut self, packet: Packet) {
        if self.failure.is_some() {
            return;
        }
        self.output.clear();
        if let Err(e) = packet.write(&mut self.output) {
            self.failure = Some(e);
            return;
        }
        // WebSocket.send snapshots the bytes before returning.
        unsafe { indev_ws_send(self.id, self.output.as_ptr(), self.output.len()) };
    }

    fn refill(&mut self) -> io::Result<bool> {
        // Keep only the incomplete packet. Even a maximum-sized explosion
        // (65536 triples) fits within 256 KiB.
        let left = self.input.len() - self.start;
        if left >= 256 * 1024 {
            return Err(invalid("Network packet too large"));
        }
        self.input.copy_within(self.start.., 0);
        self.input.truncate(left);
        self.start = 0;
        self.input.reserve(32 * 1024);
        let spare = self.input.spare_capacity_mut();
        // JS synchronously writes at most spare.len() bytes; no view survives
        // this call or a subsequent Wasm memory growth.
        let n = unsafe { indev_ws_read(self.id, spare.as_mut_ptr().cast(), spare.len()) };
        if n < 0 {
            return Err(self.error());
        }
        unsafe { self.input.set_len(left + n as usize) };
        Ok(n > 0)
    }

    pub(super) fn poll(&mut self) -> io::Result<Option<Packet>> {
        if let Some(err) = self.failure.take() {
            return Err(err);
        }
        loop {
            let mut bytes = &self.input[self.start..];
            if !bytes.is_empty() {
                match Packet::read(&mut bytes) {
                    Ok(Packet::Disconnect(reason)) => {
                        return Err(io::Error::new(io::ErrorKind::ConnectionAborted, reason))
                    }
                    Ok(packet) => {
                        self.start = self.input.len() - bytes.len();
                        return Ok(Some(packet));
                    }
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => (),
                    Err(e) => return Err(e),
                }
            }
            if !self.refill()? {
                return Ok(None);
            }
        }
    }

    pub(super) async fn wait(&mut self, deadline: Instant) -> io::Result<Packet> {
        poll_fn(|_| {
            if now() >= deadline {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Level transfer timed out",
                )));
            }
            if self.budget > 0 {
                if let Some(packet) = self.poll()? {
                    self.budget -= 1;
                    return Poll::Ready(Ok(packet));
                }
            }
            self.budget = 512;
            Poll::Pending
        })
        .await
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        unsafe { indev_ws_close(self.id) };
    }
}
