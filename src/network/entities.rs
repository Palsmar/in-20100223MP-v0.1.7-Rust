use super::{invalid, Client};
use crate::physics::Bounds;
use crate::protocol::metadata_fields;
use crate::{Entity, Event, Packet, Player, Stack, World};
use glam::{IVec3, Vec3};
use std::io;

// Keep the authoritative target separate from the displayed position while interpolating.
pub(super) struct Tracked {
    index: usize,
    target: Vec3,
    yaw: f32,
    pitch: f32,
    steps: u8,
    walked: f32,
    swelling: bool,
}

fn angle(b: u8) -> f32 {
    b as i8 as f32 * (360.0 / 256.0)
}
fn position(v: IVec3) -> Vec3 {
    v.as_vec3() / 32.0
}
fn equipment(id: i16, damage: i16) -> Stack {
    if id <= 0 {
        Stack::default()
    } else {
        Stack {
            id: id as u16,
            count: 1,
            damage: damage as u16,
        }
    }
}

fn knockback(pos: Vec3, velocity: &mut Vec3, x: i32, z: i32) {
    if x == -32 || z == -32 {
        return;
    }
    let away = Vec3::new(pos.x - x as f32 / 32.0, 0.0, pos.z - z as f32 / 32.0);
    *velocity = *velocity * 0.5 + away.normalize_or_zero() * 0.4;
    velocity.y = (velocity.y + 0.4).min(0.4);
}

fn push_player(p: &mut Player, other: &Entity) {
    if p.health <= 0 || other.health <= 0 || other.id == p.id || !matches!(other.kind, 0 | 48..) {
        return;
    }
    // Indev expands the player's 0.6-wide box by 0.2 on each horizontal side.
    if !Bounds::body(p.pos, 1.0, 1.8).intersects(Bounds::entity(other, 0.0)) {
        return;
    }
    let mut away = p.pos - other.pos;
    away.y = 0.0;
    let distance_sq = away.length_squared();
    if distance_sq >= 0.01 {
        // Java divides by distance twice. Only predict our half of the push:
        // the other player's position belongs to their own client.
        p.vel += away * (0.05 / distance_sq);
    }
}

fn hurt_sound(kind: u8, dead: bool) -> &'static str {
    match (kind, dead) {
        (50, true) => "mob.creeperdeath",
        (50, false) => "mob.creeper",
        (90, true) => "mob.pigdeath",
        (90, false) => "mob.pig",
        (91, _) => "mob.sheep",
        _ => "random.hurt",
    }
}

impl Tracked {
    fn new(index: usize, e: &Entity) -> Self {
        Self {
            index,
            target: e.pos,
            yaw: e.yaw,
            pitch: e.pitch,
            steps: 0,
            walked: 0.0,
            swelling: false,
        }
    }

    fn move_to(&mut self, kind: u8, pos: IVec3) {
        self.target = position(pos);
        // PlayerSpawn sends feet, but subsequent player updates send eye height.
        if kind == 0 {
            self.target.y -= 1.62;
        }
        self.steps = 3;
    }

    fn metadata(&mut self, e: &mut Entity, raw: &[u8]) {
        for (header, bytes) in metadata_fields(raw) {
            match (e.kind, header) {
                (91, 16) => e.sheared = bytes[0] & 16 != 0,
                (50, 16) => self.swelling = bytes[0] as i8 > 0,
                _ => (),
            }
        }
    }

    fn rotate(&mut self, yaw: u8, pitch: u8) {
        self.yaw = angle(yaw);
        self.pitch = angle(pitch);
        self.steps = 3;
    }

    fn advance(&mut self, e: &mut Entity) {
        e.prev_pos = e.pos;
        if self.steps != 0 {
            let fraction = 1.0 / self.steps as f32;
            e.pos = e.pos.lerp(self.target, fraction);
            let delta = (self.yaw - e.yaw + 180.0).rem_euclid(360.0) - 180.0;
            e.yaw += delta * fraction;
            e.pitch += (self.pitch - e.pitch) * fraction;
            self.steps -= 1;
        }
        e.age += 1;
        if e.health <= 0 {
            e.death_time += 1;
        }
        if e.hurt_time > 0 {
            e.hurt_time -= 1;
        }
        if e.fire > 0 {
            e.fire -= 1;
        }
        if e.swing > 0.0 {
            e.swing += 0.125;
            if e.swing >= 1.0 {
                e.swing = 0.0;
            }
        }
        if e.kind == 20 && e.fuse > 0 {
            e.fuse -= 1;
        }
        if e.kind == 50 {
            e.fuse = (e.fuse + if self.swelling { 1 } else { -1 }).clamp(0, 30);
        }
    }
}

impl Client {
    pub(super) fn tick_entities(&mut self, w: &mut World, p: &mut Player) {
        for tracked in self.entities.values_mut() {
            let e = &mut w.entities[tracked.index];
            if tracked.swelling && e.fuse == 0 {
                w.events.push(Event::Sound("random.fuse", e.pos, 1.0, 0.5));
            }
            tracked.advance(e);
            push_player(p, e);
            if e.kind == 0 {
                let delta = e.pos - e.prev_pos;
                tracked.walked += delta.x.hypot(delta.z) * 0.6;
                if tracked.walked >= 1.0 {
                    tracked.walked %= 1.0;
                    let pos = e.pos;
                    let id = w.get((pos - Vec3::Y * 0.2).floor().as_ivec3());
                    if !matches!(id, 0 | 8..=11) {
                        w.events.push(Event::Sound(
                            crate::item::sound(id),
                            pos,
                            0.15,
                            crate::item::sound_pitch(id),
                        ));
                    }
                }
            }
        }
    }

    fn insert(&mut self, w: &mut World, id: i32, mut e: Entity, meta: &[u8]) -> io::Result<()> {
        let index = self
            .entities
            .get(&id)
            .map_or(w.entities.len(), |old| old.index);
        if index >= 65536 {
            return Err(invalid("Too many network entities"));
        }
        e.id = id;
        let mut tracked = Tracked::new(index, &e);
        tracked.metadata(&mut e, meta);
        if index == w.entities.len() {
            w.entities.push(e);
        } else {
            w.entities[index] = e;
        }
        self.entities.insert(id, tracked);
        Ok(())
    }

    pub(super) fn entity_packet(
        &mut self,
        w: &mut World,
        p: &mut Player,
        packet: Packet,
    ) -> io::Result<()> {
        use Packet as P;
        match packet {
            P::Player(id, name, pos, yaw, pitch, held) => {
                let mut e = Entity::new(0, position(pos));
                e.name = name;
                e.yaw = angle(yaw);
                e.pitch = angle(pitch);
                e.stack = equipment(held as i16, 0);
                self.insert(w, id, e, &[])?;
            }
            P::Mob(id, kind, pos, yaw, pitch, meta) => {
                let mut e = Entity::new(kind, position(pos));
                e.yaw = angle(yaw);
                e.pitch = angle(pitch);
                self.insert(w, id, e, &meta)?;
            }
            P::Item(id, stack, pos, vel, yaw, pitch) => {
                let mut e = Entity::new(1, position(pos));
                e.stack = stack;
                e.vel = vel.as_vec3() / 128.0;
                e.yaw = yaw as f32;
                e.pitch = pitch as f32;
                self.insert(w, id, e, &[])?;
            }
            P::Vehicle(id, kind, pos, owner, vel) => {
                let kind = match kind {
                    50 => 20,
                    60 => 10,
                    _ => return Ok(()),
                };
                let mut e = Entity::new(kind, position(pos));
                e.owner = owner;
                e.vel = vel.as_vec3() / 8000.0;
                if kind == 10 {
                    e.yaw = (-e.vel.x).atan2(e.vel.z).to_degrees();
                    e.pitch = -e.vel.y.atan2(e.vel.x.hypot(e.vel.z)).to_degrees();
                }
                self.insert(w, id, e, &[])?;
            }
            P::Painting(id, title, pos, dir) => {
                if self.placements.painted(pos) {
                    p.swing = 0.01;
                }
                let mut e = Entity::new(9, pos.as_vec3());
                e.name = title;
                e.direction = dir;
                self.insert(w, id, e, &[])?;
            }
            P::Destroy(id) => {
                if let Some(track) = self.entities.remove(&id) {
                    w.entities.swap_remove(track.index);
                    if let Some(swapped) = w.entities.get(track.index) {
                        if let Some(other) = self.entities.get_mut(&swapped.id) {
                            other.index = track.index;
                        }
                    }
                }
            }
            P::Collect(id, collector) => {
                if let Some(track) = self.entities.get(&id) {
                    let who = if self.entities.contains_key(&collector) {
                        collector
                    } else {
                        p.id
                    };
                    w.events.push(Event::Sound(
                        "random.pop",
                        w.entities[track.index].pos,
                        0.2,
                        2.0,
                    ));
                    w.events.push(Event::Collect(id, who));
                }
            }
            P::Fire(id, ticks) if id == p.id || id == -1 => p.fire = ticks,
            P::Velocity(id, vel) if id == -1 || id == p.id => p.vel = vel.as_vec3() / 8000.0,
            P::Status(id, status @ (2 | 3), x, z) if id == p.id || id == -1 => {
                if p.hurt_time <= 0 {
                    w.events.push(Event::Hurt(p.id));
                    w.events.push(Event::Sound("random.hurt", p.pos, 1.0, 1.0));
                }
                p.hurt_time = 10;
                if status == 3 {
                    p.health = 0;
                } else {
                    knockback(p.pos, &mut p.vel, x, z);
                }
            }
            P::Entity(id)
            | P::Teleport(id, ..)
            | P::Relative(id, ..)
            | P::RelativeLook(id, ..)
            | P::EntityLook(id, ..)
            | P::Velocity(id, _)
            | P::Metadata(id, _)
            | P::Fire(id, _)
            | P::Equipment(id, ..)
            | P::Status(id, ..)
            | P::Arm(id, _)
            | P::Revive(_, id) => {
                let Some(t) = self.entities.get_mut(&id) else {
                    return Ok(());
                };
                let e = &mut w.entities[t.index];
                match packet {
                    // Despite their names, protocol 8's compact moves carry
                    // absolute signed bytes, not deltas from the previous pose.
                    P::Teleport(_, pos, yaw, pitch) | P::RelativeLook(_, pos, yaw, pitch) => {
                        t.move_to(e.kind, pos);
                        t.rotate(yaw, pitch);
                    }
                    P::Relative(_, pos) => t.move_to(e.kind, pos),
                    P::EntityLook(_, yaw, pitch) => t.rotate(yaw, pitch),
                    P::Velocity(_, vel) => e.vel = vel.as_vec3() / 8000.0,
                    P::Metadata(_, meta) => t.metadata(e, &meta),
                    P::Fire(_, ticks) => e.fire = ticks,
                    P::Equipment(_, slot, item, damage) => {
                        let stack = equipment(item, damage);
                        match slot {
                            0 => e.stack = stack,
                            1..=4 => e.armor[4 - slot as usize] = stack,
                            _ => (),
                        }
                    }
                    P::Status(_, status @ (2 | 3), x, z) => {
                        e.hurt_time = 10;
                        if status == 3 {
                            e.health = 0;
                        } else {
                            knockback(e.pos, &mut e.vel, x, z);
                        }
                        w.events.push(Event::Hurt(id));
                        w.events.push(Event::Sound(
                            hurt_sound(e.kind, status == 3),
                            e.pos,
                            1.0,
                            1.0,
                        ));
                    }
                    P::Arm(..) => e.swing = 0.01,
                    P::Revive(true, _) => {
                        e.health = 20;
                        e.fire = 0;
                        e.death_time = 0;
                        e.hurt_time = 0;
                    }
                    _ => (),
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearby_player_pushes_idle_client_without_replacing_velocity() {
        let mut world = World::new(16, 16, 16);
        let mut player = Player::new("Local", &world);
        player.pos = Vec3::splat(8.);
        player.vel = Vec3::new(0.02, 0.1, 0.);
        let other = Entity::new(0, player.pos + Vec3::new(0.5, 1., -0.5));
        push_player(&mut player, &other);
        assert!(player.vel.abs_diff_eq(Vec3::new(-0.03, 0.1, 0.05), 1e-6));
        world.move_player(&mut player, 0., 0., false);
        assert!(player.pos.x < 8. && player.pos.z > 8.);
    }

    #[test]
    fn contact_requires_a_live_body_and_horizontal_separation() {
        let world = World::new(16, 16, 16);
        let mut player = Player::new("Local", &world);
        player.pos = Vec3::splat(8.);
        for offset in [
            Vec3::ZERO,
            Vec3::X * 0.05,
            Vec3::Z * 0.81,
            Vec3::Y * 2. + Vec3::X * 0.5,
        ] {
            let other = Entity::new(0, player.pos + offset);
            push_player(&mut player, &other);
            assert_eq!(player.vel, Vec3::ZERO);
        }
        let pos = player.pos + Vec3::X * 0.5;
        let mut dead = Entity::new(0, pos);
        dead.health = 0;
        push_player(&mut player, &dead);
        push_player(&mut player, &Entity::new(1, pos));
        assert_eq!(player.vel, Vec3::ZERO);
    }

    #[test]
    fn player_spawn_uses_feet_but_tracking_uses_eyes() {
        let feet = Vec3::new(8., 6., 12.);
        let mut e = Entity::new(0, feet);
        let mut t = Tracked::new(0, &e);
        t.rotate(64, 0);
        t.advance(&mut e);
        assert_eq!(e.pos, feet);

        // A second absolute update can arrive before interpolation finishes.
        t.move_to(e.kind, IVec3::new(256, 243, 384));
        t.advance(&mut e);
        t.move_to(e.kind, IVec3::new(-128, 83, 127));
        for _ in 0..3 {
            t.advance(&mut e);
        }
        let expected = Vec3::new(-4., 83. / 32. - 1.62, 127. / 32.);
        assert!(e.pos.abs_diff_eq(expected, 1e-6));
    }

    #[test]
    fn mob_tracking_preserves_wire_height() {
        let mut e = Entity::new(91, Vec3::splat(12.));
        let mut t = Tracked::new(0, &e);
        t.move_to(e.kind, IVec3::new(64, 96, 32));
        for _ in 0..3 {
            t.advance(&mut e);
        }
        assert_eq!(e.pos, Vec3::new(2., 3., 1.));
    }
}
