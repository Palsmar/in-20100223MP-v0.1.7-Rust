use crate::{protocol, valid_name, Config, Link, Packet};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};

enum State {
    Connected,
    Challenged(u128),
    Checking(Receiver<Option<String>>),
}

pub(super) struct Pending {
    pub link: Link,
    state: State,
}

impl Pending {
    pub fn new(link: Link) -> Self {
        Self {
            link,
            state: State::Connected,
        }
    }

    /// Only a completed login can transition to gameplay. Waiting sockets are
    /// counted against the pending limit, including during HTTPS verification.
    pub fn poll(&mut self, cfg: &Config) -> Result<Option<String>, &'static str> {
        if self.link.since.elapsed() > Duration::from_secs(30) {
            return Err("Took too long to log in");
        }
        if let State::Checking(reply) = &self.state {
            return match reply.try_recv() {
                Ok(Some(name)) => Ok(Some(name)),
                Err(TryRecvError::Empty) => Ok(None),
                _ => Err("Unable to verify your Minecraft session"),
            };
        }
        match self.link.packet() {
            Some(Packet::Handshake(_)) if matches!(self.state, State::Connected) => {
                let secret = if cfg.online {
                    let mut bytes = [0u8; 16];
                    getrandom::fill(&mut bytes).map_err(|_| "Cannot generate login challenge")?;
                    let challenge = u128::from_be_bytes(bytes);
                    self.state = State::Challenged(challenge);
                    format!("{challenge:x}")
                } else {
                    String::from("-")
                };
                self.link.send(&Packet::Handshake(secret));
            }
            Some(Packet::Login(v, name, password, _)) => {
                if v != protocol::VERSION {
                    return Err("Wrong protocol version.");
                }
                if !valid_name(&name) {
                    return Err("Illegal name.");
                }
                if cfg.password.as_ref().is_some_and(|p| password != *p) {
                    return Err("Wrong password!");
                }
                if !cfg.online {
                    return Ok(Some(name));
                }
                let State::Challenged(challenge) = self.state else {
                    return Err("Handshake required");
                };
                let (tx, rx) = mpsc::channel();
                thread::Builder::new()
                    .name("indev-verify".into())
                    .spawn(move || {
                        let verified = indev::session::has_joined(&name, challenge);
                        let _ = tx.send(verified.then_some(name));
                    })
                    .map_err(|_| "Session service unavailable")?;
                self.state = State::Checking(rx);
            }
            Some(Packet::KeepAlive) | None => (),
            _ => return Err("Protocol error"),
        }
        Ok(None)
    }
}
