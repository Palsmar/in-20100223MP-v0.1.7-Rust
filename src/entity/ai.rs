use super::{Entity, Player, World};
use crate::{item, world::SIDES, Event};
use glam::{IVec3, Vec3};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

fn feet(q: IVec3) -> Vec3 {
    q.as_vec3() + Vec3::new(0.5, 0.0, 0.5)
}
fn heuristic(a: IVec3, b: IVec3) -> i32 {
    (a - b).abs().element_sum()
}

impl World {
    pub fn spawn_mobs(&mut self, players: &[&mut Player]) {
        let difficulty = [0, 3, 4, 6][self.difficulty.min(3) as usize];
        let monster_limit = self.blocks.len() * 10 / (64 * 64 * 64) * difficulty / 4;
        let animal_limit = (self.width * self.depth / 4000) as usize;
        for (hostile, enabled, limit) in [
            (true, self.spawn_mobs, monster_limit),
            (false, self.spawn_animals, animal_limit),
        ] {
            if !enabled || limit == 0 {
                continue;
            }
            let mut count = self
                .entities
                .iter()
                .filter(|e| {
                    if hostile {
                        matches!(e.kind, 49..=54)
                    } else {
                        matches!(e.kind, 90 | 91)
                    }
                })
                .count();
            for _ in 0..4 {
                if count >= limit {
                    break;
                }
                let kind = if hostile {
                    [51, 50, 52, 54, 0][self.range(5) as usize]
                } else {
                    90 + self.range(2) as u8
                };
                if kind == 0 {
                    continue;
                }
                let x = self.range(self.width);
                let y = if hostile {
                    self.range(self.height).min(self.range(self.height))
                } else {
                    self.range(self.height)
                };
                let z = self.range(self.depth);
                for _ in 0..2 {
                    let mut q = IVec3::new(x, y, z);
                    for _ in 0..3 {
                        q.x += self.range(6) - self.range(6);
                        q.z += self.range(6) - self.range(6);
                        if !self.editable(q)
                            || !item::solid(self.get(q - IVec3::Y))
                            || self.get(q) != 0
                        {
                            continue;
                        }
                        let pos = feet(q);
                        if if players.is_empty() {
                            pos.distance_squared(self.spawn.as_vec3()) < 1024.0
                        } else {
                            players.iter().any(|p| p.pos.distance_squared(pos) < 1024.0)
                        } {
                            continue;
                        }
                        let light = self.light_at(q);
                        if hostile && light > self.range(8) as u8
                            || !hostile && (light <= 8 || self.get(q - IVec3::Y) != 2)
                        {
                            continue;
                        }
                        let mut e = Entity::new(kind, pos);
                        let (width, height) = e.size();
                        if !self.clear(pos, width, height)
                            || self
                                .entities
                                .iter()
                                .any(|m| m.pos.distance_squared(pos) < 1.0)
                        {
                            continue;
                        }
                        e.yaw = self.unit() * 360.;
                        self.spawn_entity(e);
                        count += 1;
                    }
                }
            }
        }
    }

    // Four-way A* over ground cells, permitting a one-block jump and a
    // three-block drop. A partial route is useful for targets behind a wall.
    fn route(&self, start: IVec3, goal: IVec3, size: (f32, f32), path: &mut Vec<IVec3>) {
        path.clear();
        if !self.contains(start) || start == goal {
            return;
        }
        let mut open = BinaryHeap::new();
        let mut costs = HashMap::new();
        open.push(Reverse((0, 0, self.index(start))));
        costs.insert(start, (0, start));
        let mut best = start;
        while let Some(Reverse((_, cost, index))) = open.pop() {
            let q = self.point(index);
            if cost != costs[&q].0 {
                continue;
            }
            if heuristic(q, goal) < heuristic(best, goal) {
                best = q;
            }
            if q == goal || costs.len() > 512 {
                break;
            }
            for d in SIDES {
                let mut n = q + d;
                if !self.editable(n) || (n - start).abs().max_element() > 16 {
                    continue;
                }
                let clear = |v: IVec3| self.clear(feet(v), size.0, size.1);
                if !clear(n) {
                    n += IVec3::Y;
                    if !self.editable(n) || !clear(n) || !clear(q + IVec3::Y) {
                        continue;
                    }
                }
                while n.y > 1
                    && q.y - n.y <= 3
                    && !item::solid(self.get(n - IVec3::Y))
                    && !matches!(self.get(n), 8 | 9)
                {
                    n -= IVec3::Y;
                }
                if q.y - n.y > 3 || matches!(self.get(n), 10 | 11 | 51) || !clear(n) {
                    continue;
                }
                let next = cost + 1 + (q.y - n.y).abs();
                if costs.get(&n).is_some_and(|(v, _)| *v <= next) {
                    continue;
                }
                costs.insert(n, (next, q));
                open.push(Reverse((next + heuristic(n, goal), next, self.index(n))));
            }
        }
        while best != start {
            path.push(best);
            best = costs[&best].1;
        }
    }

    fn wander(&mut self, e: &mut Entity) {
        let start = e.pos.floor().as_ivec3();
        let mut choice = None;
        let mut weight = f32::NEG_INFINITY;
        for _ in 0..20 {
            let q = start + IVec3::new(self.range(21) - 10, self.range(9) - 4, self.range(21) - 10);
            if !self.editable(q) || !item::solid(self.get(q - IVec3::Y)) || self.get(q) != 0 {
                continue;
            }
            let light = self.brightness(q);
            let score = match e.kind {
                90 | 91 if self.get(q - IVec3::Y) == 2 => 10.,
                90 | 91 | 53 => light - 0.5,
                _ => 0.5 - light,
            };
            if score > weight {
                weight = score;
                choice = Some(q);
            }
        }
        if let Some(q) = choice {
            self.route(start, q, e.size(), &mut e.path);
        }
        e.wander = 20 + self.range(80);
    }
    pub(super) fn mob_tick(&mut self, e: &mut Entity, players: &mut [&mut Player]) -> bool {
        let hostile = (49..=54).contains(&e.kind);
        if hostile && self.difficulty == 0 {
            return false;
        }
        let q = e.pos.floor().as_ivec3();
        let size = e.size();
        let from = e.pos + Vec3::Y * (size.1 * 0.85);
        let bright = self.brightness(q);
        if matches!(e.kind, 51 | 54)
            && bright > 0.5
            && self.sees_sky(q)
            && self.unit() * 30.0 < (bright - 0.4) * 2.0
        {
            e.fire = 300;
        }
        let target = if hostile && !(e.kind == 52 && bright >= 0.5 && e.target == 0) {
            players
                .iter()
                .enumerate()
                .filter(|(_, p)| p.health > 0 && p.survival && p.pos.distance_squared(e.pos) < 256.)
                .min_by(|(_, a), (_, b)| {
                    a.pos
                        .distance_squared(e.pos)
                        .total_cmp(&b.pos.distance_squared(e.pos))
                })
                .map(|(i, _)| i)
        } else {
            None
        };
        let mut attack = None;
        if let Some(i) = target {
            let p = &players[i];
            if self.visible(from, p.eye()) {
                e.target = p.id;
                attack = Some((p.eye(), Some(i)));
            }
        }
        if attack.is_none() && e.target != 0 {
            if let Some(mob) = self
                .entities
                .iter()
                .find(|m| m.id == e.target && m.health > 0 && m.pos.distance_squared(e.pos) < 256.)
            {
                if self.visible(from, mob.center()) {
                    attack = Some((mob.center(), None));
                }
            }
        }
        let mut moving = false;
        let mut jump = false;
        let mut fusing = false;
        if let Some((point, player)) = attack {
            let diff = point - from;
            let distance = diff.length();
            e.yaw = (-diff.x).atan2(diff.z).to_degrees();
            e.pitch = (-diff.y).atan2(diff.x.hypot(diff.z)).to_degrees();
            moving = distance > 1.3;
            match e.kind {
                50 if distance < if e.fuse > 0 { 7.0 } else { 3.0 } => {
                    moving = false;
                    fusing = true;
                    if e.fuse == 0 {
                        self.events
                            .push(Event::Sound("random.fuse", e.pos, 1.0, 0.5));
                    }
                    e.fuse += 1;
                    if e.fuse >= 30 {
                        self.explode(e.pos, 3.0, players);
                        return false;
                    }
                }
                51 if distance < 10.0 => {
                    moving = false;
                    if e.attack_time == 0 {
                        self.arrow(
                            e.id,
                            from,
                            diff + Vec3::Y * diff.x.hypot(diff.z) * 0.2,
                            0.6,
                            12.0,
                        );
                        e.attack_time = 30;
                    }
                }
                52 if (2.0..6.0).contains(&distance) && self.range(10) == 0 && e.on_ground => {
                    e.vel = super::look(e.yaw, 0.0) * 0.4 + Vec3::Y * 0.4;
                }
                _ if distance < 2.5 && e.attack_time == 0 => {
                    e.attack_time = 20;
                    let damage = match e.kind {
                        54 => 5,
                        53 => 50,
                        _ => 2,
                    };
                    if let Some(i) = player {
                        self.hit_player(players[i], damage, e.pos);
                    } else if let Some(other) = self.entities.iter_mut().find(|m| m.id == e.target)
                    {
                        other.hit(damage, e.pos, e.id);
                    }
                }
                _ => {}
            }
            if moving
                && (e.age % 12 == 0
                    || e.path.is_empty()
                        && !self.clear(e.pos + super::look(e.yaw, 0.) * 0.55, size.0, size.1))
            {
                self.route(
                    q,
                    (point - Vec3::Y * 1.5).floor().as_ivec3(),
                    size,
                    &mut e.path,
                );
            }
        } else {
            if e.kind == 52 && bright > 0.5 && self.range(100) == 0 {
                e.target = 0;
            }
            if e.wander <= 0 {
                self.wander(e);
            } else {
                e.wander -= 1;
            }
            e.pitch *= 0.9;
        }
        if e.kind == 50 && !fusing {
            e.fuse = (e.fuse - 1).max(0);
        }
        while let Some(&next) = e.path.last() {
            let diff = feet(next) - e.pos;
            if diff.x.hypot(diff.z) < size.0.max(0.5) * 0.75 {
                e.path.pop();
                continue;
            }
            if attack.is_none() || moving {
                let turn = ((-diff.x).atan2(diff.z).to_degrees() - e.yaw + 180.0).rem_euclid(360.0)
                    - 180.0;
                e.yaw += turn.clamp(-30., 30.);
                jump = diff.y > 0.4;
                moving = true;
            }
            break;
        }
        if matches!(self.at(e.pos), 8..=11) {
            jump = self.range(5) != 0;
        }
        let speed = match e.kind {
            53 | 54 => 0.5,
            52 => 0.8,
            _ => 0.7,
        };
        let wish = if moving {
            super::look(e.yaw, 0.0) * speed
        } else {
            Vec3::ZERO
        };
        self.travel(&mut e.pos, &mut e.vel, size, &mut e.on_ground, wish, jump);
        if e.on_ground {
            let fall = (e.fall_distance - 3.).ceil() as i16;
            if fall > 0 {
                e.hit(fall, e.pos, 0);
            }
            e.fall_distance = 0.0;
        } else if !matches!(self.at(e.pos), 8..=11) {
            e.fall_distance += (e.prev_pos.y - e.pos.y).max(0.0);
        }
        if let Some(player) = players
            .iter_mut()
            .find(|p| p.pos.distance_squared(e.pos) < 0.7)
        {
            let push = ((player.pos - e.pos) * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero() * 0.05;
            e.vel -= push;
            player.vel += push;
        }
        if matches!(e.kind, 90 | 91) && self.range(1000) == 0 {
            let name = if e.kind == 90 { "mob.pig" } else { "mob.sheep" };
            let pitch = 0.8 + self.unit() * 0.4;
            self.events.push(Event::Sound(name, e.pos, 1.0, pitch));
        }
        true
    }
    pub(super) fn hit_player(&self, p: &mut Player, damage: i16, source: Vec3) {
        let old = p.health;
        p.hurt(match self.difficulty {
            0 => 0,
            1 => damage / 3 + 1,
            3 => damage * 3 / 2,
            _ => damage,
        });
        if p.health < old {
            let dir = ((p.pos - source) * Vec3::new(1., 0., 1.)).normalize_or_zero();
            p.vel = p.vel * 0.5 + dir * 0.4;
            p.vel.y = (p.vel.y + 0.4).min(0.4);
        }
    }
}
