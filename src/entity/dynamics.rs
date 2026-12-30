use super::{Entity, Player, World};
use crate::{item, physics::Bounds, Event, Stack};
use glam::{IVec3, Vec3};
use std::collections::HashSet;

impl World {
    pub(crate) fn tick_entities(&mut self, players: &mut [&mut Player]) {
        // Temporarily detach the actor being updated. Its attacks can now mutate
        // the others; newborn projectiles and drops start on the next tick.
        for i in (0..self.entities.len()).rev() {
            let mut e = self.entities.swap_remove(i);
            e.prev_pos = e.pos;
            e.age += 1;
            if e.shake > 0 {
                e.shake -= 1;
            }
            if e.attack_time > 0 {
                e.attack_time -= 1;
            }
            let keep = match e.kind {
                1 | 20 => self.loose_entity(&mut e, players),
                9 => {
                    if e.health <= 0 || e.age % 100 == 0 && !self.art_supported(&e) {
                        self.drop_stack(e.center(), Stack::new(321, 1));
                        false
                    } else {
                        true
                    }
                }
                10 => self.arrow_tick(&mut e, players),
                48..=54 | 90 | 91 => self.living_tick(&mut e, players),
                _ => true,
            };
            if keep && e.pos.y >= -128.0 {
                self.entities.push(e);
                let last = self.entities.len() - 1;
                self.entities.swap(i, last);
            }
        }
    }
    fn living_tick(&mut self, e: &mut Entity, players: &mut [&mut Player]) -> bool {
        let tile = self.at(e.pos + Vec3::Y * 0.2);
        if matches!(tile, 8 | 9) {
            e.fire = 0;
            e.fall_distance = 0.;
        }
        if matches!(tile, 10 | 11) {
            e.hit(10, e.pos, 0);
            e.fire = 600;
        }
        if tile == 51 {
            e.fire = 300;
        }
        if e.fire > 0 {
            if e.fire % 20 == 0 {
                e.hit(1, e.pos, 0);
            }
            e.fire -= 1;
        }
        if matches!(self.at(e.pos + Vec3::Y * e.size().1 * 0.85), 8 | 9) {
            e.air -= 1;
            if e.air <= -20 {
                e.hit(2, e.pos, 0);
                e.air = 0;
            }
        } else {
            e.air = 300;
        }
        if e.hurt_time == 10 {
            let name = match (e.kind, e.health <= 0) {
                (50, true) => "mob.creeperdeath",
                (50, false) => "mob.creeper",
                (90, true) => "mob.pigdeath",
                (90, false) => "mob.pig",
                (91, _) => "mob.sheep",
                _ => "random.hurt",
            };
            self.events.push(Event::Sound(name, e.pos, 1.0, 1.0));
            self.events.push(Event::Hurt(e.id));
            if e.kind == 91 && !e.sheared && e.target != 0 {
                e.sheared = true;
                for _ in 0..1 + self.range(3) {
                    self.drop_stack(e.center(), Stack::new(36, 1));
                }
            }
        }
        if e.hurt_time > 0 {
            e.hurt_time -= 1;
        }
        if e.health <= 0 {
            if e.death_time == 0 {
                let drop = match e.kind {
                    50 => 289,
                    51 => 262,
                    52 => 287,
                    53 | 54 => 288,
                    90 => 319,
                    _ => 0,
                };
                if drop != 0 {
                    for _ in 0..self.range(3) {
                        self.drop_stack(e.center(), Stack::new(drop, 1));
                    }
                }
            }
            e.death_time += 1;
            return e.death_time <= 20;
        }
        self.mob_tick(e, players)
    }
    pub(crate) fn prime(&mut self, p: IVec3, chain: bool) {
        let mut tnt = Entity::new(20, p.as_vec3() + Vec3::splat(0.5));
        let angle = self.unit() * std::f32::consts::TAU;
        tnt.vel = Vec3::new(-angle.sin() * 0.02, 0.2, -angle.cos() * 0.02);
        if chain {
            tnt.fuse = 10 + self.range(20);
        } else {
            self.events
                .push(Event::Sound("random.fuse", tnt.pos, 1., 1.));
        }
        self.spawn_entity(tnt);
    }
    fn loose_entity(&mut self, e: &mut Entity, players: &mut [&mut Player]) -> bool {
        let (w, h) = e.size();
        e.vel.y -= 0.04;
        let moved = self.slide(e.pos - Vec3::Y * h * 0.5, (w, h), e.vel, false);
        e.pos += moved;
        e.on_ground = moved.y != e.vel.y && e.vel.y < 0.0;
        e.vel = moved * 0.98;
        if e.on_ground {
            e.vel *= Vec3::new(0.7, -0.5, 0.7);
        }
        if e.kind == 20 {
            e.fuse -= 1;
            if e.fuse <= 0 {
                self.explode(e.pos, 4.0, players);
                return false;
            }
            return true;
        }
        if e.health <= 0 || e.age >= 6000 || e.stack.empty() {
            return false;
        }
        if matches!(self.at(e.pos), 10 | 11) {
            e.vel = Vec3::new(self.unit() * 0.4 - 0.2, 0.2, self.unit() * 0.4 - 0.2);
            self.events
                .push(Event::Sound("random.fizz", e.pos, 0.4, 2.0));
        }
        if e.pickup_delay > 0 {
            e.pickup_delay -= 1;
        } else {
            for p in players {
                if p.health > 0 && Bounds::entity(e, 0.).intersects(Bounds::body(p.pos, 2.6, 1.8)) {
                    e.stack = p.inv.add(e.stack);
                    if e.stack.empty() {
                        self.collect(e, p);
                        return false;
                    }
                }
            }
        }
        true
    }
    fn collect(&mut self, e: &Entity, p: &Player) {
        self.events.push(Event::Collect(e.id, p.id));
        self.events
            .push(Event::Sound("random.pop", p.pos, 0.2, 2.0));
    }
    pub(crate) fn arrow(&mut self, owner: i32, pos: Vec3, dir: Vec3, speed: f32, spread: f32) {
        let mut e = Entity::new(10, pos);
        e.owner = owner;
        let mut jitter = || (self.unit() + self.unit() + self.unit() - 1.5) * 0.015 * spread;
        e.vel = (dir.normalize_or_zero() + Vec3::new(jitter(), jitter(), jitter())) * speed;
        self.spawn_entity(e);
        let pitch = 1. / (self.unit() * 0.4 + 0.8);
        self.events.push(Event::Sound("random.bow", pos, 1., pitch));
    }
    fn arrow_tick(&mut self, e: &mut Entity, players: &mut [&mut Player]) -> bool {
        if e.on_ground {
            if self.get(e.stuck) == e.in_tile {
                for p in players.iter_mut() {
                    if e.owner == p.id
                        && e.shake == 0
                        && p.pos.distance_squared(e.pos) < 3.0
                        && p.inv.add(Stack::new(262, 1)).empty()
                    {
                        self.collect(e, p);
                        return false;
                    }
                }
                return e.age < 1200;
            }
            e.on_ground = false;
            e.vel *= 0.2;
        }
        let dir = e.vel.normalize_or_zero();
        let block = self.raycast(e.pos, dir, e.vel.length());
        let mut distance = block.map_or(e.vel.length(), |b| b.distance);
        let mut hit = None;
        for (i, m) in self.entities.iter().enumerate() {
            if m.kind < 48 || m.health <= 0 || m.id == e.owner && e.age < 5 {
                continue;
            }
            if let Some((t, _)) = Bounds::entity(m, 0.3).ray(e.pos, dir, distance) {
                hit = Some((false, i));
                distance = t;
            }
        }
        let player_shot = players.iter().any(|p| p.id == e.owner);
        if !player_shot || self.pvp {
            for (i, p) in players.iter().enumerate() {
                if p.health <= 0 || p.id == e.owner && e.age < 5 {
                    continue;
                }
                if let Some((t, _)) =
                    Bounds::body(p.pos - Vec3::Y * 0.3, 1.2, 2.4).ray(e.pos, dir, distance)
                {
                    hit = Some((true, i));
                    distance = t;
                }
            }
        }
        if hit.is_some() || block.is_some() {
            self.events.push(Event::Sound("random.drr", e.pos, 1., 1.2));
        }
        if let Some((is_player, i)) = hit {
            if is_player {
                self.hit_player(players[i], 4, e.pos);
            } else {
                self.entities[i].hit(4, e.pos, e.owner);
            }
            return false;
        }
        e.yaw = (-dir.x).atan2(dir.z).to_degrees();
        e.pitch = (-dir.y).asin().to_degrees();
        if let Some(b) = block {
            e.on_ground = true;
            e.stuck = b.pos;
            e.in_tile = self.get(b.pos);
            e.shake = 7;
            e.age = 0;
            e.pos += dir * (b.distance - 0.05);
        } else {
            e.pos += e.vel;
            e.vel *= if matches!(self.at(e.pos), 8 | 9) {
                0.8
            } else {
                0.99
            };
            e.vel.y -= 0.03;
        }
        e.age < 1200
    }
    fn blast(&self, center: Vec3, radius: f32, body: Bounds) -> (i16, Vec3) {
        let delta = (body.min + body.max) * 0.5 - center;
        let fraction = 1.0 - delta.length() / radius;
        if fraction < 0. {
            return (0, Vec3::ZERO);
        }
        let mut visible = 0;
        for x in 0..3 {
            for z in 0..3 {
                for y in 0..5 {
                    let t = Vec3::new(x as f32 * 0.5, y as f32 * 0.25, z as f32 * 0.5);
                    if self.visible(center, body.min + t * (body.max - body.min)) {
                        visible += 1;
                    }
                }
            }
        }
        let power = fraction * visible as f32 / 45.0;
        (
            ((power * power + power) * 4.0 * radius + 1.) as i16,
            delta.normalize_or_zero() * power,
        )
    }
    pub(super) fn explode(&mut self, center: Vec3, size: f32, players: &mut [&mut Player]) {
        self.events
            .push(Event::Sound("random.explode", center, 4.0, 0.7));
        if !self.mob_griefing {
            self.events.push(Event::Explosion(center, size, Vec::new()));
            return;
        }
        let mut blocks = HashSet::new();
        for x in 0..16 {
            for y in 0..16 {
                for z in 0..16 {
                    if [x, y, z].iter().all(|&a| a != 0 && a != 15) {
                        continue;
                    }
                    let step = (IVec3::new(x, y, z).as_vec3() - Vec3::splat(7.5)).normalize() * 0.3;
                    let mut power = size * (0.7 + self.unit() * 0.6);
                    let mut pos = center;
                    while power > 0.0 {
                        let p = pos.floor().as_ivec3();
                        if !self.editable(p) {
                            break;
                        }
                        let id = self.get(p);
                        if id != 0 {
                            power -= (item::resistance(id) + 0.3) * 0.3;
                            if power > 0.0 && id != 7 {
                                blocks.insert(p);
                            }
                        }
                        pos += step;
                        power -= 0.225;
                    }
                }
            }
        }
        for player in players {
            let (damage, push) = self.blast(center, 2. * size, Bounds::body(player.pos, 0.6, 1.8));
            player.hurt(damage);
            player.vel += push;
        }
        for i in 0..self.entities.len() {
            let (damage, push) =
                self.blast(center, 2. * size, Bounds::entity(&self.entities[i], 0.0));
            if damage > 0 {
                let e = &mut self.entities[i];
                e.hit(damage, center, 0);
                e.vel += push;
            }
        }
        let destroyed: Vec<_> = blocks.into_iter().collect();
        for &p in &destroyed {
            if self.get(p) == 46 {
                self.prime(p, true);
            }
            let drops = self.unit() < 0.3;
            self.remove_tile(p, drops);
        }
        self.events.push(Event::Explosion(center, size, destroyed));
    }
}
