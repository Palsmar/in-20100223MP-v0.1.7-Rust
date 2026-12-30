//! Protocol 8 over native TCP workers or a browser WebSocket byte stream.
mod actions;
mod entities;
mod login;
#[cfg_attr(target_arch = "wasm32", path = "network/websocket.rs")]
mod transport;

use crate::{item, Event, Packet, Player, Window, World};
use actions::{Digging, PendingClick};
use entities::Tracked;
use glam::{IVec3, Vec3};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use transport::Connection;

#[cfg(target_arch = "wasm32")]
use transport::{now, Instant};
#[cfg(not(target_arch = "wasm32"))]
fn now() -> Instant {
    Instant::now()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Poll {
    Playing,
    /// Hand the connection to `Client::change_level` before polling again.
    LevelInit,
}

pub struct Client {
    conn: Connection,
    pub server_name: String,
    pub motd: String,
    pub user_type: u8,
    pub messages: Vec<String>,
    pub voices: Vec<(i32, Vec<u8>)>,
    pub can_respawn: bool,
    ticks: u64,
    last_pos: Vec3,
    last_angles: (f32, f32),
    last_packet: Instant,
    selected: usize,
    digging: Option<Digging>,
    placements: actions::Placements,
    hit_delay: u8,
    got_health: bool,
    inventory: Window,
    transaction: i16,
    pending: VecDeque<PendingClick>,
    entities: HashMap<i32, Tracked>,
}

fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

fn center(pos: IVec3) -> Vec3 {
    pos.as_vec3() + 0.5
}

fn block_change(w: &mut World, pos: IVec3, id: u8, data: u8) {
    if w.contains(pos) {
        w.set(pos, id, data);
        // Network worlds do not have a simulation/server draining the journal.
        w.changes.clear();
    }
}

impl Client {
    pub fn poll(&mut self, w: &mut World, p: &mut Player) -> io::Result<Poll> {
        let start = now();
        let mut received = 0;
        while let Some(packet) = self.conn.poll()? {
            self.last_packet = start;
            if matches!(packet, Packet::LevelInit) {
                return Ok(Poll::LevelInit);
            }
            self.handle(packet, w, p)?;
            // Native has a continuously refilled channel. A slow browser frame
            // can span many server ticks: drain extra batches on a time budget.
            received += 1;
            if received % 256 == 0
                && (!cfg!(target_arch = "wasm32") || now() >= start + Duration::from_millis(4))
            {
                break;
            }
        }
        if start >= self.last_packet + Duration::from_secs(60) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(Poll::Playing)
    }

    pub fn chat(&mut self, msg: &str) {
        let msg = msg.trim();
        if !msg.is_empty() {
            self.conn
                .send(Packet::Chat(msg.chars().take(100).collect()));
        }
    }

    pub fn voice(&mut self, data: Vec<u8>) {
        if data.is_empty() {
            return;
        }
        if data.len() <= 1024 {
            self.conn.send(Packet::Microphone(-1, data));
        } else {
            for frame in data.chunks(1024) {
                self.conn.send(Packet::Microphone(-1, frame.to_vec()));
            }
        }
    }

    pub fn tick(&mut self, w: &mut World, p: &mut Player) {
        self.ticks += 1;
        w.ticks += 1;
        if w.day_cycle {
            w.time = (w.time + 1) % 24000;
        }
        self.hit_delay = self.hit_delay.saturating_sub(1);
        self.placements.expire(self.ticks);
        if p.fire > 0 {
            p.fire -= 1;
        }
        if p.survival && matches!(w.get(p.eye().floor().as_ivec3()), 8 | 9) {
            p.air -= 1;
            if p.air <= -20 {
                p.air = 0;
            }
        } else {
            p.air = 300;
        }
        self.tick_entities(w, p);
        self.sync_selected(p);
        if self.ticks % 20 == 0 {
            self.conn.send(Packet::KeepAlive);
        }
        let moved = p.pos != self.last_pos;
        let rotated = (p.yaw, p.pitch) != self.last_angles;
        let movement = if (moved && rotated) || self.ticks % 100 == 0 {
            Packet::Move(p.pos, p.eye().y, p.yaw, p.pitch, p.on_ground)
        } else if moved {
            Packet::Position(p.pos, p.eye().y, p.on_ground)
        } else if rotated {
            Packet::Look(p.yaw, p.pitch, p.on_ground)
        } else {
            Packet::Flying(p.on_ground)
        };
        self.conn.send(movement);
        self.last_pos = p.pos;
        self.last_angles = (p.yaw, p.pitch);
    }

    fn correct(&mut self, packet: Packet, w: &World, p: &mut Player) -> io::Result<()> {
        // A server teleport specifies the eyes; the echo and all subsequent
        // client movement specify feet followed by the separate eye stance.
        if let Packet::Position(pos, ..) | Packet::Move(pos, ..) = packet {
            if pos.abs().max_element() > 1_000_000.0 {
                return Err(invalid("Invalid teleport coordinates"));
            }
            p.pos = w.clear_spawn(pos - Vec3::Y * 1.62);
            p.prev_pos = p.pos;
            self.last_pos = p.pos;
        }
        if let Packet::Look(yaw, pitch, _) | Packet::Move(_, _, yaw, pitch, _) = packet {
            p.yaw = yaw;
            p.pitch = pitch;
            self.last_angles = (yaw, pitch);
        }
        p.vel = Vec3::ZERO;
        let echo = match packet {
            Packet::Move(_, _, yaw, pitch, ground) => {
                Packet::Move(p.pos, p.eye().y, yaw, pitch, ground)
            }
            Packet::Position(_, _, ground) => Packet::Position(p.pos, p.eye().y, ground),
            other => other,
        };
        self.conn.send(echo);
        Ok(())
    }

    fn handle(&mut self, packet: Packet, w: &mut World, p: &mut Player) -> io::Result<()> {
        use Packet::*;
        match packet {
            KeepAlive => (),
            Chat(msg) => self.messages.push(msg),
            UserType(status) => self.user_type = status,
            Settings(author, name, created, cloud, sky, fog, height, ground, water, fluid) => {
                w.name = name;
                w.author = author;
                w.created = created;
                w.cloud_color = cloud;
                w.sky_color = sky;
                w.fog_color = fog;
                w.cloud_height = height.into();
                w.ground_level = ground.into();
                w.water_level = water.into();
                w.default_fluid = fluid;
            }
            Spawn(pos) => w.spawn = pos,
            Time(time, _) => w.time = time.rem_euclid(24000),
            Gamemode(mode) => {
                w.survival = mode == 0;
                p.survival = w.survival;
            }
            Flying(..) | Position(..) | Move(..) | Look(..) => self.correct(packet, w, p)?,
            Health(value) => {
                if self.got_health && value < p.health && p.hurt_time <= 0 {
                    p.hurt_time = 10;
                    w.events.push(Event::Hurt(p.id));
                    w.events.push(Event::Sound("random.hurt", p.pos, 1.0, 1.0));
                }
                self.got_health = true;
                p.health = value;
            }
            Revive(false, _) => {
                self.can_respawn = false;
                w.events
                    .push(Event::Sound("random.wood click", p.pos, 1.0, 1.0));
                self.messages
                    .push("Respawning is disabled on this server.".into());
            }
            Revive(true, id) if id == -1 || id == p.id => {
                p.health = 20;
                p.hurt_time = 0;
                p.fire = 0;
                p.air = 300;
                p.mining = 0.0;
                self.digging = None;
            }
            Block(pos, id, data) => {
                // A right click alone doesn't mean the held item was used.
                // Swing once on confirmation, never on a failed use or echo.
                if self.placements.block(w, pos, id) {
                    p.swing = 0.01;
                }
                block_change(w, pos, id, data);
                if self
                    .digging
                    .as_ref()
                    .is_some_and(|d| d.pos == pos && (id == 0 || d.id != id))
                {
                    self.digging = None;
                    p.mining = 0.0;
                }
            }
            Sound(pos, 3) => {
                w.events
                    .push(Event::Sound("random.bow", pos.as_vec3() / 32.0, 1.0, 1.0))
            }
            Sound(pos, 2) => self.placements.sound(w, pos),
            Sound(pos, 1) => {
                let tile = w.get(pos);
                if tile != 0 {
                    w.events.push(Event::Sound(
                        item::break_sound(tile),
                        center(pos),
                        1.0,
                        item::sound_pitch(tile) * 0.8,
                    ));
                }
            }
            Sound(..) => (),
            Explosion(pos, size, blocks) => {
                for &b in &blocks {
                    block_change(w, b, 0, 0);
                }
                w.events.push(Event::Sound("random.explode", pos, 4.0, 0.7));
                w.events.push(Event::Explosion(pos, size, blocks));
            }
            Microphone(id, data) => {
                if self.entities.contains_key(&id) {
                    self.voices.push((id, data));
                }
            }
            Open(..) | Close(..) | Items(..) | Slot(..) | Progress(..) | Transaction(..) => {
                self.window_packet(p, packet)?
            }
            Player(..) | Entity(..) | Teleport(..) | EntityLook(..) | Relative(..)
            | RelativeLook(..) | Destroy(..) | Equipment(..) | Arm(..) | Collect(..) | Item(..)
            | Vehicle(..) | Mob(..) | Velocity(..) | Metadata(..) | Status(..) | Painting(..)
            | Fire(..) | Revive(..) => self.entity_packet(w, p, packet)?,
            _ => return Err(invalid("Unexpected packet during play")),
        }
        Ok(())
    }
}
