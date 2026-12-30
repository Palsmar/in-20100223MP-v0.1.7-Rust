use super::Mode;
use std::{
    io::{self, BufWriter, Cursor, Read, Write},
    net::TcpStream,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tungstenite::{
    handshake::server::{ErrorResponse, Request, Response},
    http::{header::ORIGIN, StatusCode},
    protocol::{
        frame::{
            coding::{Data, OpCode},
            Frame, FrameHeader,
        },
        WebSocketConfig,
    },
    Bytes, Message, WebSocket,
};

// Only socket workers take this lock. Tungstenite generates control replies on
// the reader, which must not interleave with a partially written binary frame.
pub(super) struct Output(Mutex<Option<BufWriter<TcpStream>>>);

impl Output {
    fn write(
        &self,
        close: bool,
        f: impl FnOnce(&mut BufWriter<TcpStream>) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut guard = self.0.lock().unwrap();
        let out = guard.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        let result = f(out).and_then(|_| out.flush());
        if close || result.is_err() {
            // Never flush a partial frame again on drop after a write error.
            let _ = guard.take().unwrap().into_parts();
        }
        result
    }

    pub(super) fn send(&self, bytes: &[u8]) -> io::Result<()> {
        // Bound browser buffering and let pongs through during a large level
        // transfer. Write the shared snapshot directly, without cloning it.
        let header = FrameHeader {
            opcode: OpCode::Data(Data::Binary),
            ..FrameHeader::default()
        };
        for chunk in bytes.chunks(64 * 1024) {
            self.write(false, |out| {
                header
                    .format(chunk.len() as u64, out)
                    .map_err(io::Error::other)?;
                out.write_all(chunk)
            })?;
        }
        Ok(())
    }

    pub(super) fn close(&self) {
        let _ = self.write(true, |out| {
            Frame::close(None).format(out).map_err(io::Error::other)
        });
    }
}

struct Wire {
    socket: TcpStream,
    mode: Arc<OnceLock<Mode>>,
    deadline: Instant,
    closing: bool,
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.mode.get().is_none() {
            // A per-read timeout alone would let slow HTTP headers trickle in.
            let left = self.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.socket.set_read_timeout(Some(left))?;
        }
        self.socket.read(buf)
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(Mode::WebSocket(out)) = self.mode.get() {
            out.write(self.closing, |w| w.write_all(buf))?;
            Ok(buf.len())
        } else {
            self.socket.write(buf)
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

struct Input {
    ws: WebSocket<Wire>,
    remaining: Cursor<Bytes>,
}

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // Message boundaries are unrelated to the protocol-8 packet stream.
        while self.remaining.position() == self.remaining.get_ref().len() as u64 && !buf.is_empty()
        {
            match self.ws.read().map_err(io::Error::other)? {
                Message::Binary(data) => self.remaining = Cursor::new(data),
                Message::Ping(_) => self.ws.flush().map_err(io::Error::other)?,
                Message::Pong(_) => (),
                Message::Close(_) => {
                    self.ws.get_mut().closing = true;
                    let _ = self.ws.flush();
                    return Ok(0);
                }
                Message::Text(_) | Message::Frame(_) => {
                    return Err(io::ErrorKind::InvalidData.into())
                }
            }
        }
        self.remaining.read(buf)
    }
}

pub(super) fn upgrade(
    socket: TcpStream,
    origins: &[String],
    mode: Arc<OnceLock<Mode>>,
) -> Option<impl Read> {
    let wire = Wire {
        socket,
        mode: Arc::clone(&mode),
        deadline: Instant::now() + Duration::from_secs(5),
        closing: false,
    };
    let check = |request: &Request, response: Response| {
        let headers = request.headers().get_all(ORIGIN);
        let mut values = headers.iter();
        let origin = values.next().and_then(|v| v.to_str().ok());
        if values.next().is_none() && origin.is_some_and(|s| origins.iter().any(|a| a == s)) {
            Ok(response)
        } else {
            let mut denied = ErrorResponse::new(None);
            *denied.status_mut() = StatusCode::FORBIDDEN;
            Err(denied)
        }
    };
    let config = WebSocketConfig::default()
        .read_buffer_size(8192)
        .max_frame_size(Some(1024 * 1024))
        .max_message_size(Some(1024 * 1024));
    let ws = tungstenite::accept_hdr_with_config(wire, check, Some(config)).ok()?;
    let socket = &ws.get_ref().socket;
    socket
        .set_read_timeout(Some(Duration::from_secs(60)))
        .ok()?;
    let writer = BufWriter::new(socket.try_clone().ok()?);
    mode.set(Mode::WebSocket(Output(Mutex::new(Some(writer)))))
        .ok()?;
    Some(Input {
        ws,
        remaining: Cursor::new(Bytes::new()),
    })
}
