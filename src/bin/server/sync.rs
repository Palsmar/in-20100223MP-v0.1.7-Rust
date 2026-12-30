use crate::{broadcast, transport::Link, Client, Server};
use glam::{IVec3, Vec3};
use indev::{Entity, Event, Packet, Player, Stack, Window, World};
use std::collections::hash_map::Entry;

fn fixed(v: Vec3) -> IVec3 {
    (v * 32.).floor().as_ivec3()
}
fn rotation(angle: f32) -> u8 {
    (angle * (256. / 360.)).floor() as i32 as u8
}
pub fn velocity(v: Vec3) -> IVec3 {
    (v.clamp(Vec3::splat(-3.9), Vec3::splat(3.9)) * 8000.).as_ivec3()
}

pub fn position(p: &Player) -> Packet {
    // Java sends the eye position for a server teleport, but feet in the client's reply.
    let eye = p.eye();
    Packet::Move(eye, eye.y, p.yaw, p.pitch, p.on_ground)
}

#[derive(Clone, Copy)]
struct Pose {
    pos: IVec3,
    yaw: u8,
    pitch: u8,
}
impl Pose {
    fn new(pos: Vec3, yaw: f32, pitch: f32) -> Self {
        Self {
            pos: fixed(pos),
            yaw: rotation(yaw),
            pitch: rotation(pitch),
        }
    }
    fn player(p: &Player) -> Self {
        Self::new(p.eye(), p.yaw, p.pitch)
    }
    fn update(&mut self, id: i32, next: Self) -> Option<Packet> {
        let turn = next.yaw != self.yaw || next.pitch != self.pitch;
        if !turn && next.pos == self.pos {
            return None;
        }
        *self = next;
        // The Java client assigns the signed bytes as absolute coordinates,
        // even on look-only updates where omitted coordinates default to zero.
        if self.pos.min_element() < -128 || self.pos.max_element() > 127 {
            Some(Packet::Teleport(id, self.pos, self.yaw, self.pitch))
        } else if turn {
            Some(Packet::RelativeLook(id, self.pos, self.yaw, self.pitch))
        } else {
            Some(Packet::Relative(id, self.pos))
        }
    }
}

fn equipment(p: &Player) -> [Stack; 5] {
    let [helmet, chest, legs, boots] = p.inv.armor;
    [p.held(), boots, legs, chest, helmet]
}
fn equip(id: i32, slot: usize, item: Stack) -> Packet {
    Packet::Equipment(
        id,
        slot as i16,
        if item.empty() { -1 } else { item.id as i16 },
        item.damage as i16,
    )
}

fn player_spawn(p: &Player) -> [Packet; 2] {
    let pose = Pose::player(p);
    [
        // Unlike tracking updates, PlayerSpawnPacket encodes feet.
        Packet::Player(
            p.id,
            p.name.clone(),
            fixed(p.pos),
            pose.yaw,
            pose.pitch,
            p.held().id,
        ),
        // Vanilla cancels its render offset on the first tracking update.
        // Send one even if the player is standing still when someone joins.
        Packet::Teleport(p.id, pose.pos, pose.yaw, pose.pitch),
    ]
}

pub fn spawn_player(link: &mut Link, p: &Player) {
    for packet in &player_spawn(p) {
        link.send(packet);
    }
    for (slot, item) in equipment(p).into_iter().enumerate() {
        if !item.empty() {
            link.send(&equip(p.id, slot, item));
        }
    }
    if p.fire > 0 {
        link.send(&Packet::Fire(p.id, p.fire));
    }
    if p.health <= 0 {
        link.send(&Packet::Status(p.id, 3, 0, 0));
    }
}

// Track sent slots in protocol order (crafting/armor, main inventory, hotbar).
// Compare against the live container, including changes by other players.
pub struct View {
    pose: Pose,
    equipment: [Stack; 5],
    health: i16,
    fire: i32,
    inventory: Window,
    id: u8,
    items: Vec<Stack>,
    cursor: Stack,
    progress: [i32; 3],
}
impl View {
    pub fn new(p: &Player) -> Self {
        Self {
            pose: Pose::player(p),
            equipment: equipment(p),
            health: p.health,
            fire: p.fire,
            inventory: Window::inventory(),
            id: 0,
            items: Vec::new(),
            cursor: Stack::default(),
            progress: [-1; 3],
        }
    }
    pub fn inventory(&mut self, p: &Player, link: &mut Link, force: bool) {
        let w = p.window.as_ref().unwrap_or(&self.inventory);
        let changed = w.id != self.id;
        if changed {
            if self.id != 0 {
                link.send(&Packet::Close(self.id));
            }
            if w.kind != 3 {
                let size = if w.kind == 1 { 9 } else { w.slots.len() as u8 };
                link.send(&Packet::Open(w.id, w.kind, w.title.clone(), size));
            }
            self.id = w.id;
            self.progress = [-1; 3];
        }
        if changed || force || self.items.is_empty() {
            let packet = Packet::Items(w.id, w.items(&p.inv));
            link.send(&packet);
            if let Packet::Items(_, items) = packet {
                self.items = items;
            }
        } else {
            for (slot, last) in self.items.iter_mut().enumerate() {
                let s = w.get(&p.inv, slot as i16);
                if *last != s {
                    link.send(&Packet::Slot(w.id, slot as i16, s));
                    *last = s;
                }
            }
        }
        if changed || force || self.cursor != p.inv.cursor {
            self.cursor = p.inv.cursor;
            link.send(&Packet::Slot(255, -1, self.cursor));
        }
        if w.kind == 2 {
            for (i, n) in [w.cook, w.burn, w.fuel].into_iter().enumerate() {
                if self.progress[i] != n || force {
                    self.progress[i] = n;
                    link.send(&Packet::Progress(w.id, i as i16, n as i16));
                }
            }
        }
    }
}

impl Client {
    pub fn sync_inventory(&mut self, force: bool) {
        self.view.inventory(&self.player, &mut self.link, force);
    }
    pub fn initial_state(&mut self, w: &World) {
        let p = &self.player;
        for packet in [
            Packet::Finalize(
                w.width as i16,
                w.depth as i16,
                w.height as i16,
                w.sky_light(),
                w.time,
                w.sky_brightness,
            ),
            Packet::Settings(
                w.author.clone(),
                w.name.clone(),
                w.created,
                w.cloud_color,
                w.sky_color,
                w.fog_color,
                w.cloud_height as i16,
                w.ground_level as i16,
                w.water_level as i16,
                w.default_fluid,
            ),
            Packet::Gamemode(u8::from(!p.survival)),
            Packet::UserType(if self.op { 100 } else { 0 }),
            Packet::Spawn(w.spawn),
            position(p),
            Packet::Velocity(-1, velocity(p.vel)),
            Packet::Health(p.health),
            Packet::Fire(-999, p.fire),
        ] {
            self.link.send(&packet);
        }
        self.player.vel = Vec3::ZERO;
        self.sync_inventory(true);
    }
}

fn metadata(e: &Entity) -> Option<u8> {
    match e.kind {
        91 => Some(if e.sheared { 16 } else { 0 }),
        50 => Some(if e.fuse > 0 { 1 } else { 255 }),
        _ => None,
    }
}
fn spawn(e: &Entity) -> Packet {
    let pos = fixed(e.pos);
    match e.kind {
        1 => Packet::Item(
            e.id,
            e.stack,
            pos,
            (e.vel * 128.)
                .clamp(Vec3::splat(-128.), Vec3::splat(127.))
                .as_ivec3(),
            (e.yaw * 128.) as i32,
            (e.pitch * 128.) as i32,
        ),
        9 => Packet::Painting(e.id, e.name.clone(), e.pos.floor().as_ivec3(), e.direction),
        10 => Packet::Vehicle(
            e.id,
            60,
            pos,
            if e.owner > 0 { e.owner } else { e.id },
            velocity(e.vel),
        ),
        20 => Packet::Vehicle(e.id, 50, pos, 0, IVec3::ZERO),
        _ => Packet::Mob(
            e.id,
            e.kind,
            pos,
            rotation(e.yaw),
            rotation(e.pitch),
            match metadata(e) {
                Some(v) => vec![16, v, 127],
                None => vec![127],
            },
        ),
    }
}

pub struct Tracked {
    seen: u64,
    pose: Pose,
    fire: i32,
    health: i16,
    meta: Option<u8>,
    stack: Stack,
}
impl Tracked {
    pub fn new(e: &Entity, seen: u64) -> Self {
        Self {
            seen,
            pose: Pose::new(e.pos, e.yaw, e.pitch),
            fire: e.fire,
            health: e.health,
            meta: metadata(e),
            stack: e.stack,
        }
    }
}

impl Server {
    pub fn send_entities(&mut self, to: usize) {
        let link = &mut self.clients[to].link;
        for e in &self.world.entities {
            self.tracked
                .entry(e.id)
                .or_insert_with(|| Tracked::new(e, self.ticks));
            link.send(&spawn(e));
            if e.fire > 0 {
                link.send(&Packet::Fire(e.id, e.fire));
            }
        }
    }

    fn sync_entities(&mut self) {
        let clients = &mut self.clients;
        if clients.is_empty() {
            self.tracked.clear();
            return;
        }
        for e in &self.world.entities {
            let old = match self.tracked.entry(e.id) {
                Entry::Vacant(slot) => {
                    slot.insert(Tracked::new(e, self.ticks));
                    broadcast(clients, None, spawn(e));
                    if e.fire > 0 {
                        broadcast(clients, None, Packet::Fire(e.id, e.fire));
                    }
                    continue;
                }
                Entry::Occupied(slot) => slot.into_mut(),
            };
            old.seen = self.ticks;
            if e.kind == 1 && old.stack != e.stack {
                // The wire has no item-count update; replace a partially collected stack.
                broadcast(clients, None, Packet::Destroy(e.id));
                broadcast(clients, None, spawn(e));
                *old = Tracked::new(e, self.ticks);
                continue;
            }
            if e.kind != 9 {
                if let Some(packet) = old.pose.update(e.id, Pose::new(e.pos, e.yaw, e.pitch)) {
                    broadcast(clients, None, packet);
                }
            }
            if e.fire != old.fire && (e.fire <= 0 || old.fire <= 0 || self.ticks % 8 == 0) {
                old.fire = e.fire;
                broadcast(clients, None, Packet::Fire(e.id, e.fire));
            }
            if e.health < old.health {
                broadcast(clients, None, Packet::Velocity(e.id, velocity(e.vel)));
                if e.health <= 0 {
                    broadcast(clients, None, Packet::Status(e.id, 3, 0, 0));
                }
            }
            old.health = e.health;
            if metadata(e) != old.meta {
                old.meta = metadata(e);
                if let Some(value) = old.meta {
                    broadcast(clients, None, Packet::Metadata(e.id, vec![16, value, 127]));
                }
            }
        }
        self.tracked.retain(|&id, old| {
            if old.seen == self.ticks {
                return true;
            }
            broadcast(clients, None, Packet::Destroy(id));
            false
        });
    }

    fn sync_players(&mut self) {
        for i in 0..self.clients.len() {
            let c = &mut self.clients[i];
            if c.link.closed {
                continue;
            }
            c.sync_inventory(false);
            let p = &mut c.player;
            let id = p.id;
            let old = &mut c.view;
            let movement = old.pose.update(id, Pose::player(p));
            let fire =
                if old.fire != p.fire && (p.fire <= 0 || old.fire <= 0 || self.ticks % 8 == 0) {
                    old.fire = p.fire;
                    c.link.send(&Packet::Fire(-999, p.fire));
                    Some(Packet::Fire(id, p.fire))
                } else {
                    None
                };
            let died = p.health <= 0 && old.health > 0;
            let hurt = p.health < old.health;
            if p.health != old.health {
                old.health = p.health;
                c.link.send(&Packet::Health(p.health));
            }
            if p.vel != Vec3::ZERO {
                c.link.send(&Packet::Velocity(-1, velocity(p.vel)));
                p.vel = Vec3::ZERO;
            }
            let gear = equipment(p);
            let previous = std::mem::replace(&mut old.equipment, gear);
            for packet in [movement, fire].into_iter().flatten() {
                broadcast(&mut self.clients, Some(id), packet);
            }
            for (slot, s) in gear.into_iter().enumerate() {
                if previous[slot] != s {
                    broadcast(&mut self.clients, Some(id), equip(id, slot, s));
                }
            }
            if hurt {
                broadcast(&mut self.clients, Some(id), Packet::Status(id, 2, 0, 0));
            }
            if died {
                broadcast(&mut self.clients, Some(id), Packet::Status(id, 3, 0, 0));
                self.chat(format!("{} died", self.clients[i].player.name));
            }
        }
    }

    pub fn replicate(&mut self) {
        // Play break effects while the old tile is still present on clients.
        for event in self.world.events.drain(..) {
            let packet = match event {
                Event::Explosion(p, r, blocks) => Packet::Explosion(p, r, blocks),
                Event::Collect(item, who) => {
                    for c in &mut self.clients {
                        c.link.send(&Packet::Collect(
                            item,
                            if c.player.id == who { -999 } else { who },
                        ));
                    }
                    continue;
                }
                Event::Debris(p, _) => Packet::Sound(p, 1),
                Event::Sound("random.bow", p, _, _) => Packet::Sound(fixed(p), 3),
                Event::Hurt(id) if id >= 1_000_000 => Packet::Status(id, 2, 0, 0),
                _ => continue,
            };
            broadcast(&mut self.clients, None, packet);
        }
        for &p in &self.world.changes {
            broadcast(
                &mut self.clients,
                None,
                Packet::Block(p, self.world.get(p), self.world.meta(p)),
            );
        }
        self.world.changes.clear();
        self.world.dirty.clear();
        if self.ticks % 20 == 0 {
            broadcast(
                &mut self.clients,
                None,
                Packet::Time(self.world.time, self.world.sky_light()),
            );
        }
        if self.ticks % 50 == 0 {
            broadcast(&mut self.clients, None, Packet::KeepAlive);
        }
        self.sync_players();
        self.sync_entities();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn player_spawns_at_feet_and_turns_at_eye_height() {
        let mut p = Player::new("Alex", &World::new(16, 16, 16));
        p.pos = Vec3::new(8., 6., 12.);
        p.yaw = 0.;
        let [spawn, initial] = player_spawn(&p);
        assert!(matches!(
            spawn,
            Packet::Player(_, _, pos, ..) if pos == IVec3::new(256, 192, 384)
        ));
        assert_eq!(
            initial,
            Packet::Teleport(p.id, IVec3::new(256, 243, 384), 0, 0)
        );
        let mut pose = Pose::player(&p);
        p.yaw = 90.;
        assert_eq!(
            pose.update(1, Pose::player(&p)),
            Some(Packet::Teleport(1, IVec3::new(256, 243, 384), 64, 0))
        );
    }

    #[test]
    fn compact_moves_use_absolute_signed_coordinates() {
        let mut pose = Pose::new(Vec3::new(200., 6., 200.), 0., 0.);
        let target = Vec3::new(-4., 2., 127. / 32.);
        assert_eq!(
            pose.update(1, Pose::new(target, 90., 0.)),
            Some(Packet::RelativeLook(1, IVec3::new(-128, 64, 127), 64, 0))
        );
        assert!(pose.update(1, Pose::new(target, 90., 0.)).is_none());
        assert_eq!(
            pose.update(1, Pose::new(target + Vec3::Y, 90., 0.)),
            Some(Packet::Relative(1, IVec3::new(-128, 96, 127)))
        );
        assert_eq!(
            pose.update(1, Pose::new(target + Vec3::Z / 32., 90., 0.)),
            Some(Packet::Teleport(1, IVec3::new(-128, 64, 128), 64, 0))
        );
    }
}
