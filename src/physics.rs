use crate::{entity::look, item, world::TORCH_SUPPORT, Entity, Event, Player, World};
use glam::{IVec3, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub pos: IVec3,
    pub face: u8,
    pub distance: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}
impl Bounds {
    pub fn body(feet: Vec3, width: f32, height: f32) -> Self {
        let half = Vec3::new(width, 0.0, width) * 0.5;
        Self {
            min: feet - half,
            max: feet + half + Vec3::Y * height,
        }
    }
    pub fn block(p: IVec3, id: u8, meta: u8) -> Self {
        let origin = p.as_vec3();
        let (min, max) = match id {
            6 => (Vec3::new(0.1, 0., 0.1), Vec3::new(0.9, 0.8, 0.9)),
            37..=40 => (
                Vec3::new(0.3, 0., 0.3),
                Vec3::new(0.7, if id >= 39 { 0.4 } else { 0.6 }, 0.7),
            ),
            44 => (Vec3::ZERO, Vec3::new(1., 0.5, 1.)),
            50 if (1..=4).contains(&meta) => {
                let c = Vec3::splat(0.5) + TORCH_SUPPORT[meta as usize].as_vec3() * 0.35;
                let half = Vec3::new(0.15, 0.3, 0.15);
                (c - half, c + half)
            }
            50 => (Vec3::new(0.4, 0., 0.4), Vec3::new(0.6, 0.6, 0.6)),
            59 => (Vec3::ZERO, Vec3::new(1., 0.25, 1.)),
            _ => (Vec3::ZERO, Vec3::ONE),
        };
        Self {
            min: origin + min,
            max: origin + max,
        }
    }
    pub fn entity(e: &Entity, margin: f32) -> Self {
        let c = e.center();
        let half = e.half_size() + Vec3::splat(margin);
        Self {
            min: c - half,
            max: c + half,
        }
    }
    pub fn intersects(self, other: Self) -> bool {
        self.max.cmpgt(other.min).all() && self.min.cmplt(other.max).all()
    }
    // Slab intersection with explicit parallel-axis handling so looking exactly
    // along a block boundary cannot create NaNs or select the wrong face.
    pub fn ray(self, start: Vec3, dir: Vec3, limit: f32) -> Option<(f32, u8)> {
        let mut enter = 0.0f32;
        let mut leave = limit;
        let mut face = 0;
        for (axis, low) in [(0, 4), (1, 0), (2, 2)] {
            if dir[axis].abs() < 1e-8 {
                if start[axis] < self.min[axis] || start[axis] > self.max[axis] {
                    return None;
                }
                continue;
            }
            let a = (self.min[axis] - start[axis]) / dir[axis];
            let b = (self.max[axis] - start[axis]) / dir[axis];
            if a.min(b) >= enter {
                enter = a.min(b);
                face = low + u8::from(a > b);
            }
            leave = leave.min(a.max(b));
            if leave < enter {
                return None;
            }
        }
        (leave > 0.0).then_some((enter, face))
    }
}

impl World {
    pub fn raycast(&self, start: Vec3, dir: Vec3, limit: f32) -> Option<Hit> {
        let mut cell = start.floor().as_ivec3();
        let step = dir.signum().as_ivec3();
        let delta = dir.abs().recip();
        let boundary = cell.as_vec3() + step.max(IVec3::ZERO).as_vec3();
        let mut next = (boundary - start).abs() * delta;
        for axis in 0..3 {
            if dir[axis].abs() < 1e-8 {
                next[axis] = f32::INFINITY;
            }
        }
        loop {
            let id = self.get(cell);
            if !matches!(id, 0 | 8..=11 | 51) {
                if let Some((distance, face)) =
                    Bounds::block(cell, id, self.meta(cell)).ray(start, dir, limit)
                {
                    return Some(Hit {
                        pos: cell,
                        face,
                        distance,
                    });
                }
            }
            let axis = if next.x <= next.y && next.x <= next.z {
                0
            } else if next.y <= next.z {
                1
            } else {
                2
            };
            if next[axis] > limit || !next[axis].is_finite() {
                return None;
            }
            next[axis] += delta[axis];
            cell[axis] += step[axis];
        }
    }
    pub fn target(&self, p: &Player) -> (Option<Hit>, Option<i32>) {
        let from = p.eye();
        let dir = p.look();
        let reach = if p.survival { 4.0 } else { 5.0 };
        let block = self.raycast(from, dir, reach);
        let mut nearest =
            block
                .map_or(reach, |b| b.distance)
                .min(if p.survival { 3.0 } else { reach });
        let mut mob = None;
        for e in &self.entities {
            if matches!(e.kind, 1 | 10) || e.health <= 0 {
                continue;
            }
            if let Some((d, _)) = Bounds::entity(e, 0.1).ray(from, dir, nearest) {
                nearest = d;
                mob = Some(e.id);
            }
        }
        if mob.is_some() {
            (None, mob)
        } else {
            (block, None)
        }
    }
    pub(crate) fn visible(&self, from: Vec3, to: Vec3) -> bool {
        let v = to - from;
        self.raycast(from, v.normalize_or_zero(), v.length())
            .is_none()
    }
    pub fn spawn_position(&self) -> Vec3 {
        let mut cell = self.spawn;
        if !self.contains(cell) {
            // The Java generator can give up looking for a house site and
            // save a spawn 100 blocks above the map. Land on the surface
            // instead of inflicting a fatal fall on the first player.
            cell = cell.clamp(
                IVec3::ZERO,
                IVec3::new(self.width - 1, self.height - 1, self.depth - 1),
            );
            while cell.y > 0 && self.get(cell) == 0 {
                cell.y -= 1;
            }
            cell.y += 1;
        }
        self.clear_spawn(cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5))
    }

    // Java centers the hitbox on a teleport, but uses an eye offset when
    // walking. Converting the initial Y to feet can put them inside the
    // floor. Resolve overlaps before movement, which only clips new contacts.
    pub(crate) fn clear_spawn(&self, mut feet: Vec3) -> Vec3 {
        while feet.y >= -1.0 && feet.y < self.height as f32 {
            let previous = feet.y;
            self.obstacles(Bounds::body(feet, 0.6, 1.8), |block| {
                feet.y = feet.y.max(block.max.y);
                false
            });
            if feet.y == previous {
                break;
            }
        }
        feet
    }
    fn obstacles(&self, area: Bounds, mut visit: impl FnMut(Bounds) -> bool) -> bool {
        let lo = area.min.floor().as_ivec3();
        let hi = area.max.ceil().as_ivec3();
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    let p = IVec3::new(x, y, z);
                    let id = self.boundary_tile(p);
                    if item::solid(id) {
                        let tile = Bounds::block(p, id, 0);
                        if area.intersects(tile) && visit(tile) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
    pub fn clear(&self, pos: Vec3, width: f32, height: f32) -> bool {
        !self.obstacles(Bounds::body(pos, width, height), |_| true)
    }
    fn clip_move(&self, body: &mut Bounds, axis: usize, amount: f32) -> f32 {
        if amount == 0.0 {
            return 0.0;
        }
        let mut path = *body;
        path.min[axis] += amount.min(0.0);
        path.max[axis] += amount.max(0.0);
        let mut step = amount;
        self.obstacles(path, |b| {
            if step > 0.0 && b.min[axis] >= body.max[axis] {
                step = step.min(b.min[axis] - body.max[axis]);
            }
            if step < 0.0 && b.max[axis] <= body.min[axis] {
                step = step.max(b.max[axis] - body.min[axis]);
            }
            step == 0.0
        });
        body.min[axis] += step;
        body.max[axis] += step;
        step
    }
    pub(crate) fn slide(&self, feet: Vec3, size: (f32, f32), delta: Vec3, step: bool) -> Vec3 {
        let mut body = Bounds::body(feet, size.0, size.1);
        let dy = self.clip_move(&mut body, 1, delta.y);
        let level = body;
        let dx = self.clip_move(&mut body, 0, delta.x);
        let dz = self.clip_move(&mut body, 2, delta.z);
        if step && (dx != delta.x || dz != delta.z) {
            let mut up = level;
            let rise = self.clip_move(&mut up, 1, 0.5);
            let sx = self.clip_move(&mut up, 0, delta.x);
            let sz = self.clip_move(&mut up, 2, delta.z);
            if sx * sx + sz * sz > dx * dx + dz * dz {
                let down = self.clip_move(&mut up, 1, -rise);
                return Vec3::new(sx, dy + rise + down, sz);
            }
        }
        Vec3::new(dx, dy, dz)
    }
    pub(crate) fn travel(
        &self,
        pos: &mut Vec3,
        vel: &mut Vec3,
        size: (f32, f32),
        ground: &mut bool,
        wish: Vec3,
        jump: bool,
    ) {
        let medium = self.at(*pos + Vec3::Y * 0.4);
        let swim = matches!(medium, 8..=11);
        if jump {
            if swim {
                vel.y += 0.04;
            } else if *ground {
                vel.y = 0.42;
            }
        }
        *vel += wish * if *ground && !swim { 0.1 } else { 0.02 };
        for (axis, limit) in [(0, self.width), (2, self.depth)] {
            let v = pos[axis];
            if v < -8.0 {
                vel[axis] -= (v + 8.0) * 0.001;
            }
            if v > limit as f32 + 8.0 {
                vel[axis] -= (v - limit as f32 + 8.0) * 0.001;
            }
        }
        let moved = self.slide(*pos, size, *vel, *ground);
        *pos += moved;
        *ground = moved.y != vel.y && vel.y < 0.0;
        let wall = moved.x != vel.x || moved.z != vel.z;
        for a in 0..3 {
            if moved[a] != vel[a] {
                vel[a] = 0.0;
            }
        }
        if swim {
            *vel *= if medium <= 9 { 0.8 } else { 0.5 };
            vel.y -= 0.02;
            if wall && self.clear(*pos + *vel + Vec3::Y * 0.6, size.0, size.1) {
                vel.y = 0.3;
            }
        } else {
            let friction = if *ground { 0.91 * 0.6 } else { 0.91 };
            vel.x *= friction;
            vel.z *= friction;
            vel.y = vel.y * 0.98 - 0.08;
        }
    }
    pub fn move_player(&mut self, p: &mut Player, forward: f32, right: f32, jump: bool) {
        p.animate();
        p.prev_pos = p.pos;
        if p.health <= 0 {
            return;
        }
        let front = look(p.yaw, 0.0);
        let wish = (front * forward + front.cross(Vec3::Y) * right).clamp_length_max(1.0) * 0.98;
        self.travel(
            &mut p.pos,
            &mut p.vel,
            (0.6, 1.8),
            &mut p.on_ground,
            wish,
            jump,
        );
        let motion = p.pos - p.prev_pos;
        let before = p.walk;
        p.walk += motion.x.hypot(motion.z) * 0.6;
        if p.on_ground && p.walk.floor() != before.floor() {
            let floor = (p.pos - Vec3::Y * 0.2).floor().as_ivec3();
            let id = self.boundary_tile(floor);
            if item::solid(id) {
                self.events.push(Event::Sound(
                    item::sound(id),
                    p.pos,
                    0.15,
                    item::sound_pitch(id),
                ));
            }
        }
        let water = matches!(self.at(p.pos + Vec3::Y * 0.4), 8 | 9);
        if water && !p.wet {
            self.events.push(Event::Sound(
                "random.splash",
                p.pos,
                (motion.length() * 2.0).min(1.0),
                1.0,
            ));
        }
        p.wet = water;
    }
}
