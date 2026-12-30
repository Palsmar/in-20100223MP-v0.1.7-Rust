use crate::{broadcast, sync, Client, Server};
use glam::{IVec3, Vec3};
use indev::{item, Action, Packet, Player, Stack, World};

const FACES: [IVec3; 6] = [
    IVec3::NEG_Y,
    IVec3::Y,
    IVec3::NEG_Z,
    IVec3::Z,
    IVec3::NEG_X,
    IVec3::X,
];

fn near(p: &Player, pos: IVec3, reach: f32) -> bool {
    p.eye().distance_squared(pos.as_vec3() + Vec3::splat(0.5)) <= reach * reach
}
fn protected(w: &World, pos: IVec3) -> bool {
    (pos.x - w.spawn.x).abs().max((pos.z - w.spawn.z).abs()) <= 16
}
fn correct_block(c: &mut Client, w: &World, pos: IVec3) {
    if w.contains(pos) {
        c.link.send(&Packet::Block(pos, w.get(pos), w.meta(pos)));
    }
}
fn visible(w: &World, from: Vec3, to: Vec3) -> bool {
    let delta = to - from;
    delta.length_squared() < 36.
        && (delta.length_squared() < 0.01
            || w.raycast(from, delta.normalize(), delta.length() - 0.05)
                .is_none())
}

impl Client {
    pub fn begin_tick(&mut self) {
        if self.invincible {
            self.player.hurt_time = self.player.hurt_time.max(2);
        }
        self.chatter = self.chatter.saturating_sub(1);
        if self.chatter == 600 {
            self.chatter = 300;
            self.message("&eYou can now talk again.");
        }
        self.drops = self.drops.saturating_sub(1);
        self.audio = self.audio.saturating_sub(4096);
        self.move_budget = (self.move_budget + 0.8).min(4.5);
    }

    fn movement(
        &mut self,
        w: &World,
        position: Option<(Vec3, f32)>,
        rotation: Option<(f32, f32)>,
        grounded: bool,
    ) {
        if self.player.health <= 0 {
            return;
        }
        if let Some((yaw, pitch)) = rotation {
            if !yaw.is_finite() || !pitch.is_finite() {
                self.kick("Invalid rotation");
                return;
            }
            self.player.yaw = yaw % 360.;
            self.player.pitch = pitch.clamp(-90., 90.);
        }
        if let Some((pos, stance)) = position {
            if !pos.is_finite() || !stance.is_finite() {
                self.kick("Invalid position");
                return;
            }
            let p = &mut self.player;
            let delta = pos - p.pos;
            let horizontal = Vec3::new(delta.x, 0., delta.z).length();
            // Bound displacement across a whole burst of movement packets, not per packet.
            // Downward velocity can reach four blocks/tick on long falls.
            let cost = horizontal.max(delta.y).max(-delta.y * 0.17);
            // The finite map has a traversable water/ground apron and a lethal void.
            let in_bounds = pos.x >= -64.
                && pos.x < w.width as f32 + 64.
                && pos.z >= -64.
                && pos.z < w.depth as f32 + 64.
                && pos.y >= -256.
                && pos.y < w.height as f32 + 128.;
            let mut legal = in_bounds
                && cost <= self.move_budget
                && delta.y >= -5.
                && (stance - pos.y).abs() <= 2.;
            if legal && p.survival && delta != Vec3::ZERO {
                let clear = |v: Vec3| w.clear(v + Vec3::Y * 0.002, 0.596, 1.796);
                legal = clear(pos);
                if legal && clear(p.pos) {
                    // A half-block step moves vertically before crossing a slab's edge.
                    let steps = (delta.length() * 4.).ceil() as i32;
                    for i in 1..steps {
                        let mut mid = p.pos + delta * (i as f32 / steps as f32);
                        if delta.y.abs() <= 0.51 {
                            mid.y = p.pos.y.max(pos.y);
                        }
                        if !clear(mid) {
                            legal = false;
                            break;
                        }
                    }
                }
            }
            if !legal {
                self.link.send(&sync::position(p));
                return;
            }
            self.move_budget -= cost;
            p.pos = pos;
        }
        self.player.on_ground =
            grounded && !w.clear(self.player.pos - Vec3::Y * 0.04, 0.596, 1.796);
    }

    fn close_window(&mut self, w: &mut World) {
        w.act(&mut self.player, Action::Close);
        self.transaction = None;
        self.sync_inventory(false);
    }

    fn validate_window(&mut self, w: &mut World) -> bool {
        let Some(window) = &self.player.window else {
            return true;
        };
        let Some(pos) = window.pos else {
            return true;
        };
        let valid = near(&self.player, pos, 8.)
            && matches!((window.kind, w.get(pos)), (0, 54) | (1, 58) | (2, 61 | 62));
        if !valid {
            self.close_window(w);
        }
        valid
    }

    fn click(&mut self, w: &mut World, packet: Packet) {
        let Packet::Click(id, slot, button, number, shift, expected) = packet else {
            unreachable!()
        };
        if self.transaction.is_some() || !self.validate_window(w) {
            return;
        }
        // Inventory has no Open packet; the first click implicitly opens window 0.
        if id == 0 && self.player.window.is_none() {
            w.act(&mut self.player, Action::Inventory);
        }
        let valid = if let Some(window) = &mut self.player.window {
            window.refresh(&w.containers);
            let slots = window.slots.len() + 36;
            let valid_slot = slot == -999 || (slot >= 0 && (slot as usize) < slots);
            window.id == id
                && button <= 1
                && valid_slot
                && (if slot < 0 {
                    Stack::default()
                } else {
                    window.get(&self.player.inv, slot)
                }) == expected
        } else {
            false
        };
        if valid {
            w.act(&mut self.player, Action::Click(slot, button == 1, shift));
        } else if self.player.window.as_ref().is_some_and(|s| s.id == id) {
            self.transaction = Some((id, number));
        }
        self.link.send(&Packet::Transaction(id, number, valid));
        self.sync_inventory(!valid);
    }

    fn creative(&mut self, w: &mut World, slot: i16, mut s: Stack) {
        if self.player.survival {
            self.kick("You can't use Creative Mode while in Survival!");
            return;
        }
        let slot = if slot == -999 {
            s.id = match s.id {
                2 => 3,
                7 => 4,
                id => id,
            };
            s.count = 1;
            36 + self.player.inv.selected as i16
        } else {
            slot
        };
        let valid = s == Stack::default()
            || (item::CREATIVE.contains(&s.id)
                && s.count > 0
                && s.count <= item::max_stack(s.id)
                && s.damage <= item::durability(s.id));
        if !valid {
            self.sync_inventory(true);
            return;
        }
        match slot {
            36..=44 => w.act(&mut self.player, Action::Creative((slot - 36) as usize, s)),
            -1 if !s.empty() && self.drops < 200 => {
                self.drops += 20;
                w.act(&mut self.player, Action::CreativeDrop(s));
            }
            _ => self.sync_inventory(true),
        }
    }
}

impl Server {
    fn dig(&mut self, i: usize, status: u8, pos: IVec3, face: u8) {
        let c = &mut self.clients[i];
        let w = &mut self.world;
        if status == 4 {
            if c.drops < 200 {
                c.drops += 10;
                w.act(&mut c.player, Action::Drop);
            }
            return;
        }
        if status == 1 {
            w.act(&mut c.player, Action::Dig(pos, face, 2));
            return;
        }
        if !w.contains(pos) || face >= 6 {
            return;
        }
        if !near(&c.player, pos, 6.) || (!c.op && self.config.protection && protected(w, pos)) {
            correct_block(c, w, pos);
            return;
        }
        match status {
            0 if self.ticks != c.last_action => {
                c.last_action = self.ticks;
                if c.solid && w.get(pos) == 7 {
                    w.set(pos, 0, 0);
                } else {
                    w.act(&mut c.player, Action::Dig(pos, face, 0));
                }
            }
            2 => w.act(&mut c.player, Action::Dig(pos, face, 3)),
            _ => (),
        }
        correct_block(c, w, pos);
    }

    fn place(&mut self, i: usize, pos: IVec3, face: u8, claimed: Stack) {
        let c = &mut self.clients[i];
        let w = &mut self.world;
        if face != 255 && (face >= 6 || !w.contains(pos)) {
            return;
        }
        let allowed = self.ticks != c.last_action && c.player.window.is_none();
        let mut sound = None;
        if face == 255 {
            if allowed && !c.player.held().empty() {
                c.last_action = self.ticks;
                w.act(&mut c.player, Action::Use(IVec3::ZERO, 255));
            }
        } else {
            let dest = pos + FACES[face as usize];
            let restricted =
                !c.op && self.config.protection && (protected(w, pos) || protected(w, dest));
            if allowed && near(&c.player, pos, 8.) && !restricted {
                c.last_action = self.ticks;
                let before = w.get(dest);
                w.act(&mut c.player, Action::Use(pos, face));
                if let Some(window) = &mut c.player.window {
                    c.window_id = c.window_id % 100 + 1;
                    window.id = c.window_id;
                    c.transaction = None;
                    c.sync_inventory(false);
                } else if w.get(dest) != before && w.get(dest) != 0 {
                    if c.solid {
                        w.set(dest, 7, 0);
                    }
                    sound = Some(dest);
                }
            }
            correct_block(c, w, pos);
            correct_block(c, w, dest);
        }
        // A claimed stack is only a prediction. Never install it in the inventory.
        if claimed != c.player.held() {
            c.link.send(&Packet::Slot(
                0,
                36 + c.player.inv.selected as i16,
                c.player.held(),
            ));
        }
        if let Some(dest) = sound {
            let id = c.player.id;
            broadcast(
                &mut self.clients,
                Some(id),
                Packet::Block(dest, w.get(dest), w.meta(dest)),
            );
            broadcast(&mut self.clients, None, Packet::Sound(dest, 2));
        }
    }

    fn attack(&mut self, i: usize, id: i32) {
        let p = &self.clients[i].player;
        if p.id == id || self.clients[i].last_attack == self.ticks {
            return;
        }
        let eye = p.eye();
        if let Some(target) = self.clients.iter().position(|c| c.player.id == id) {
            let victim = &self.clients[target].player;
            if !self.world.pvp
                || victim.health <= 0
                || !visible(&self.world, eye, victim.pos + Vec3::Y * 0.9)
            {
                return;
            }
            let away = (victim.pos - p.pos) * Vec3::new(1., 0., 1.);
            let item = p.held().id;
            let victim = &mut self.clients[target].player;
            let was = victim.health;
            victim.hurt(item::damage(item));
            if was > victim.health {
                victim.vel = away.normalize_or_zero() * 0.4 + Vec3::Y * 0.4;
                let attacker = &mut self.clients[i].player;
                attacker.inv.slots[attacker.inv.selected].wear(item::attack_wear(item));
                if was > 0 && self.clients[target].player.health <= 0 {
                    self.clients[i].player.score += 10;
                }
            }
        } else if self
            .world
            .entities
            .iter()
            .any(|e| e.id == id && visible(&self.world, eye, e.center()))
        {
            self.world
                .act(&mut self.clients[i].player, Action::Attack(id));
        }
        self.clients[i].last_attack = self.ticks;
    }

    fn revive(&mut self, i: usize) {
        let c = &mut self.clients[i];
        if !self.config.revive {
            c.link.send(&Packet::Revive(false, -1));
            return;
        }
        if c.player.health > 0 {
            return;
        }
        let id = c.player.id;
        self.world.act(&mut c.player, Action::Respawn);
        c.player.hurt_time = 60;
        c.transaction = None;
        c.link.send(&Packet::Spawn(self.world.spawn));
        c.link.send(&sync::position(&c.player));
        c.link.send(&Packet::Revive(true, -1));
        c.sync_inventory(true);
        broadcast(&mut self.clients, Some(id), Packet::Revive(true, id));
        self.chat(format!("{} respawned", self.clients[i].player.name));
    }

    pub fn handle(&mut self, i: usize, packet: Packet) {
        let c = &mut self.clients[i];
        let w = &mut self.world;
        match packet {
            Packet::KeepAlive => (),
            Packet::Disconnect(_) => c.link.closed = true,
            Packet::Chat(msg) => self.receive_chat(i, &msg),
            Packet::Microphone(_, data) => {
                if self.config.voice
                    && !data.is_empty()
                    && c.audio + data.len() <= 65_536
                    && (!self.silenced || c.op)
                    && !self.muted.contains(&c.player.name)
                {
                    c.audio += data.len();
                    let id = c.player.id;
                    broadcast(&mut self.clients, Some(id), Packet::Microphone(id, data));
                }
            }
            Packet::Revive(_, _) => self.revive(i),
            Packet::Flying(g) => c.movement(w, None, None, g),
            Packet::Position(pos, stance, g) => c.movement(w, Some((pos, stance)), None, g),
            Packet::Look(yaw, pitch, g) => c.movement(w, None, Some((yaw, pitch)), g),
            Packet::Move(pos, stance, yaw, pitch, g) => {
                c.movement(w, Some((pos, stance)), Some((yaw, pitch)), g)
            }
            Packet::Close(id) => {
                if c.player.window.as_ref().is_some_and(|win| win.id == id) {
                    c.close_window(w);
                }
            }
            Packet::Transaction(id, number, _) => {
                if c.transaction == Some((id, number)) {
                    c.transaction = None;
                }
            }
            _ if c.player.health <= 0 => (),
            Packet::Dig(status, pos, face) => self.dig(i, status, pos, face),
            Packet::Place(pos, face, item) => self.place(i, pos, face, item),
            Packet::Switch(slot) => {
                if (0..9).contains(&slot) {
                    w.act(&mut c.player, Action::Select(slot as usize));
                }
            }
            Packet::UseEntity(_, target, button) => {
                if button == 1 {
                    self.attack(i, target);
                }
            }
            Packet::Arm(_, kind) => {
                if kind == 1 && c.last_swing != self.ticks {
                    c.last_swing = self.ticks;
                    w.act(&mut c.player, Action::Swing);
                    let id = c.player.id;
                    broadcast(&mut self.clients, Some(id), Packet::Arm(id, 1));
                }
            }
            Packet::Creative(slot, item) => c.creative(w, slot, item),
            pkt @ Packet::Click(..) => c.click(w, pkt),
            _ => c.kick("Protocol error, unexpected packet"),
        }
    }
}
