use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy)]
enum Kind {
    Chip(u8),
    Smoke,
    Explosion,
    Flame,
    Lava,
    Bubble,
    Splash,
}
struct Particle {
    kind: Kind,
    pos: Vec3,
    old: Vec3,
    velocity: Vec3,
    uv: Vec4,
    age: u16,
    life: u16,
    size: f32,
    shade: f32,
}
impl Particle {
    fn advance(&mut self, w: &World) -> bool {
        self.age += 1;
        if self.age >= self.life {
            return false;
        }
        self.old = self.pos;
        let (accel, drag) = match self.kind {
            Kind::Smoke => (0.004, 0.96),
            Kind::Explosion => (0.004, 0.9),
            Kind::Bubble => (0.002, 0.85),
            Kind::Flame => (0., 0.96),
            Kind::Lava => (-0.03, 0.999),
            _ => (-0.04, 0.98),
        };
        self.velocity.y += accel;
        let mut grounded = false;
        for axis in [1, 0, 2] {
            let mut next = self.pos;
            next[axis] += self.velocity[axis];
            let cell = next.floor().as_ivec3();
            let id = w.get(cell);
            let top = cell.y as f32 + if id == 44 { 0.5 } else { 1. };
            if item::solid(id)
                && next.y < top
                && !matches!(self.kind, Kind::Flame | Kind::Explosion)
            {
                if axis == 1 && self.velocity.y < 0. {
                    grounded = true;
                    self.pos.y = top + 0.001;
                }
                self.velocity[axis] = 0.;
            } else {
                self.pos = next;
            }
        }
        self.velocity *= drag;
        if grounded {
            self.velocity.x *= 0.7;
            self.velocity.z *= 0.7;
        }
        let water = matches!(w.get(self.pos.floor().as_ivec3()), 8 | 9);
        match self.kind {
            Kind::Bubble => water,
            Kind::Splash => !grounded && !water,
            _ => true,
        }
    }
}

struct Pickup {
    from: Vec3,
    stack: Stack,
    id: i32,
    collector: i32,
    age: i32,
}
pub(super) struct Effects {
    particles: Vec<Particle>,
    rng: Rng,
    items: HashMap<i32, (Vec3, Stack)>,
    pickups: Vec<Pickup>,
    wet: bool,
    eye: Vec3,
}
impl Effects {
    pub fn new() -> Self {
        Self {
            particles: Vec::new(),
            rng: Rng::new(83462),
            items: HashMap::new(),
            pickups: Vec::new(),
            wet: false,
            eye: Vec3::ZERO,
        }
    }
    pub fn event(&mut self, event: &Event) {
        match event {
            Event::Debris(cell, id) => {
                let c = cell.as_vec3();
                if self.eye.distance_squared(c) > 32. * 32. {
                    return;
                }
                for x in 0..4 {
                    for y in 0..4 {
                        for z in 0..4 {
                            let off = (ivec3(x, y, z).as_vec3() + Vec3::splat(0.5)) * 0.25;
                            self.spawn(
                                Kind::Chip(item::texture(*id, 2, 0)),
                                c + off,
                                off - Vec3::splat(0.5),
                                1.,
                            );
                        }
                    }
                }
            }
            Event::Explosion(center, radius, cells) => {
                if self.eye.distance_squared(*center) > 64. * 64. {
                    return;
                }
                for i in 0..cells.len().max(12).min(1000) {
                    let pos = if let Some(cell) = cells.get(i) {
                        cell.as_vec3() + self.rng.point()
                    } else {
                        *center + (self.rng.point() - Vec3::splat(0.5)) * (*radius)
                    };
                    let dir = pos - *center;
                    let speed = 0.5 / (dir.length() / radius.max(0.1) + 0.1)
                        * (self.rng.float() * self.rng.float() + 0.3);
                    let vel = dir.normalize_or_zero() * speed;
                    self.spawn(Kind::Explosion, (*center + pos) * 0.5, vel, 1.);
                    self.spawn(Kind::Smoke, pos, vel, 1.);
                }
            }
            Event::Collect(id, collector) => {
                if let Some((from, stack)) = self.items.remove(id) {
                    self.pickups.push(Pickup {
                        from,
                        stack,
                        id: *id,
                        collector: *collector,
                        age: -1,
                    });
                }
            }
            Event::Sound(_, _, _, _) | Event::Hurt(_) => {}
        }
    }
    fn spawn(&mut self, kind: Kind, pos: Vec3, vel: Vec3, scale: f32) {
        if self.particles.len() >= 4000 {
            return;
        }
        let rng = &mut self.rng;
        let mut uv = FULL;
        let mut size = (rng.float() + 1.) * 0.1 * scale;
        let mut shade = 1.;
        let mut velocity = vel;
        let denom = rng.float() * 0.8 + 0.2;
        let life = match kind {
            Kind::Chip(_) => {
                let d = (vel + (rng.point() - Vec3::splat(0.5)) * 0.8).normalize_or_zero();
                velocity = d
                    * ((rng.float() + rng.float() + 1.) * 0.06 * if scale < 1. { 0.2 } else { 1. })
                    + Vec3::Y * 0.1;
                let x = rng.float() * 0.75;
                let y = rng.float() * 0.75;
                uv = vec4(x, y, x + 0.25, y + 0.25);
                size *= 0.5;
                shade = 0.6;
                4. / (rng.float() * 0.9 + 0.1)
            }
            Kind::Explosion => {
                shade = 0.7 + rng.float() * 0.3;
                size = 0.1 + 0.6 * rng.float() * rng.float();
                velocity += (rng.point() - Vec3::splat(0.5)) * 0.1;
                16. / denom + 2.
            }
            Kind::Smoke => {
                shade = rng.float() * 0.3;
                size *= 0.75;
                velocity += (rng.point() - Vec3::splat(0.5)) * 0.02;
                8. / denom * scale
            }
            Kind::Flame => {
                velocity.y += 0.002;
                8. / denom + 4.
            }
            Kind::Lava => {
                velocity.y += 0.05 + 0.4 * rng.float();
                size *= rng.float() * 2. + 0.2;
                16. / denom
            }
            Kind::Bubble => {
                size *= 0.2 + 0.6 * rng.float();
                velocity += (rng.point() - Vec3::splat(0.5)) * 0.04;
                8. / denom
            }
            Kind::Splash => {
                velocity.y += 0.1 + rng.float() * 0.2;
                8. / denom
            }
        };
        self.particles.push(Particle {
            kind,
            pos,
            old: pos,
            velocity,
            uv,
            age: 0,
            life: life as u16,
            size,
            shade,
        });
    }
    pub fn tick(&mut self, w: &World, p: &Player, hit: Option<Hit>, terrain: &terrain::Terrain) {
        self.eye = p.eye();
        self.particles.retain_mut(|fx| fx.advance(w));
        self.pickups.retain_mut(|pickup| {
            pickup.age += 1;
            pickup.age < 3
        });
        self.items.clear();
        for i in 0..self.particles.len() {
            let fx = &self.particles[i];
            if matches!(fx.kind, Kind::Lava) && self.rng.float() > fx.age as f32 / fx.life as f32 {
                self.spawn(Kind::Smoke, fx.pos, fx.velocity, 1.);
            }
        }
        for entity in &w.entities {
            if p.pos.distance_squared(entity.pos) > 32. * 32. {
                continue;
            }
            if entity.kind == 1 {
                self.items.insert(entity.id, (entity.pos, entity.stack));
            }
            if entity.kind == 20 {
                self.spawn(Kind::Smoke, entity.pos + Vec3::Y * 0.5, Vec3::ZERO, 1.);
            }
            if entity.death_time == 19 {
                for _ in 0..20 {
                    let offset = self.rng.point() - Vec3::splat(0.5);
                    self.spawn(Kind::Explosion, entity.center() + offset, offset * 0.08, 1.);
                }
            }
        }
        let wet = matches!(w.get(p.pos.floor().as_ivec3()), 8 | 9);
        if wet && !self.wet && p.vel.y < 0. {
            for _ in 0..13 {
                let off = (self.rng.point() - Vec3::splat(0.5)) * vec3(1., 0., 1.);
                let pos = vec3(p.pos.x, p.pos.y.floor() + 0.92, p.pos.z) + off;
                self.spawn(Kind::Splash, pos, off * 0.14, 1.);
                self.spawn(Kind::Bubble, pos - Vec3::Y * 0.25, p.vel * 0.1, 1.);
            }
        }
        self.wet = wet;
        if let Some(h) = hit.filter(|h| p.mining > 0. && h.face < 6) {
            let id = w.get(h.pos);
            let (lo, hi) = terrain::bounds(h.pos, id, w.meta(h.pos));
            let n = N[h.face as usize].as_vec3();
            let point = (lo + hi) * 0.5
                + n * ((hi - lo) * 0.5 + Vec3::splat(0.1))
                + (self.rng.point() - Vec3::splat(0.5)) * (Vec3::ONE - n.abs()) * (hi - lo) * 0.8;
            self.spawn(
                Kind::Chip(item::texture(id, h.face, w.meta(h.pos))),
                point,
                n * 0.1,
                0.6,
            );
        }
        for cell in terrain.nearby_effects() {
            let c = cell.as_vec3();
            if c.distance_squared(p.pos) > 256. || self.rng.float() > 0.125 {
                continue;
            }
            match w.get(cell) {
                50 => {
                    let n = terrain::torch_offset(w.meta(cell));
                    let pos = c + vec3(0.5, 0.7 + n.length_squared() * 0.22, 0.5) + n * 0.27;
                    self.spawn(Kind::Smoke, pos, Vec3::ZERO, 1.);
                    self.spawn(Kind::Flame, pos, Vec3::ZERO, 1.);
                }
                51 => {
                    for _ in 0..3 {
                        let pos = c + self.rng.point();
                        self.spawn(Kind::Smoke, pos, Vec3::ZERO, 2.5);
                    }
                }
                62 => {
                    let n = N[w.meta(cell).clamp(2, 5) as usize].as_vec3();
                    let pos = c
                        + vec3(0.5, self.rng.float() * 0.375, 0.5)
                        + n * 0.52
                        + n.cross(Vec3::Y) * (self.rng.float() - 0.5) * 0.6;
                    self.spawn(Kind::Smoke, pos, Vec3::ZERO, 1.);
                    self.spawn(Kind::Flame, pos, Vec3::ZERO, 1.);
                }
                10 | 11 if self.rng.float() < 0.01 => {
                    let pos = c + vec3(self.rng.float(), 0.91, self.rng.float());
                    self.spawn(Kind::Lava, pos, Vec3::ZERO, 1.);
                }
                _ => {}
            }
        }
    }
    pub fn draw(&self, w: &World, p: &Player, b: &mut Batch, t: &Textures, s: &Scene) {
        for pickup in &self.pickups {
            let to = if pickup.collector == p.id {
                p.prev_pos.lerp(p.pos, s.alpha) + Vec3::Y * 1.1
            } else if let Some(e) = w.entities.iter().find(|e| e.id == pickup.collector) {
                e.center()
            } else {
                continue;
            };
            let pos = pickup
                .from
                .lerp(to, ((pickup.age.max(0) as f32 + s.alpha) / 3.).powi(2));
            actors::dropped(
                b,
                t,
                s,
                pickup.stack,
                pos,
                0.,
                pickup.id,
                w.brightness(pos.floor().as_ivec3()),
            );
        }
        for chips in [false, true] {
            for fx in &self.particles {
                if chips != matches!(fx.kind, Kind::Chip(_)) {
                    continue;
                }
                let pos = fx.old.lerp(fx.pos, s.alpha);
                if !s.frustum.visible(pos, fx.size) {
                    continue;
                }
                let progress = (fx.age as f32 + s.alpha) / fx.life as f32;
                let smoke = 7 - ((progress * 8.) as u8).min(7);
                let mut brightness = w.brightness(pos.floor().as_ivec3());
                let mut size = fx.size;
                let tex = match fx.kind {
                    Kind::Chip(i) => i,
                    Kind::Smoke => {
                        size *= (progress * 32.).min(1.);
                        smoke
                    }
                    Kind::Explosion => smoke,
                    Kind::Flame => {
                        size *= 1. - progress * progress * 0.5;
                        brightness += (1. - brightness) * progress;
                        48
                    }
                    Kind::Lava => {
                        size *= 1. - progress * progress;
                        brightness = 1.;
                        49
                    }
                    Kind::Bubble => 32,
                    Kind::Splash => 16,
                };
                b.quad(
                    plane(pos, s.right * size, s.up * size),
                    fx.uv,
                    grey(fx.shade * brightness),
                    tile(tex, 0xf0),
                );
            }
            b.flush(Some(if chips { &t.terrain } else { &t.particles }));
        }
    }
}
