use crate::{Inventory, Stack, Window, World};
use glam::{IVec3, Vec3};

mod ai;
mod dynamics;

#[derive(Clone, Debug)]
pub struct Player {
    pub id: i32,
    pub name: String,
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub health: i16,
    pub air: i32,
    pub fire: i32,
    pub hurt_time: i32,
    pub score: i32,
    pub survival: bool,
    pub remote: bool,
    pub inv: Inventory,
    pub window: Option<Window>,
    pub swing: f32,
    pub mining: f32,
    pub walk: f32,
    pub fall_distance: f32,
    pub(crate) dig: Option<Dig>,
    pub(crate) dead: bool,
    pub(crate) wet: bool,
    spill: i32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Dig {
    pub pos: IVec3,
    pub id: u8,
    pub start: u64,
    pub finishing: bool,
}

pub fn look(yaw: f32, pitch: f32) -> Vec3 {
    let (sin, cos) = yaw.to_radians().sin_cos();
    let (up, horiz) = pitch.to_radians().sin_cos();
    Vec3::new(-sin * horiz, -up, cos * horiz)
}

impl Player {
    pub fn new(name: &str, world: &World) -> Self {
        let pos = world.spawn_position();
        Self {
            id: -999,
            name: name.into(),
            pos,
            prev_pos: pos,
            vel: Vec3::ZERO,
            yaw: world.spawn_yaw,
            pitch: 0.0,
            on_ground: false,
            health: 20,
            air: 300,
            fire: 0,
            hurt_time: 0,
            score: 0,
            survival: world.survival,
            remote: false,
            inv: Inventory::new(world.survival),
            window: None,
            swing: 0.0,
            mining: 0.0,
            walk: 0.0,
            fall_distance: 0.0,
            dig: None,
            dead: false,
            wet: false,
            spill: 0,
        }
    }
    pub fn eye(&self) -> Vec3 {
        self.pos + Vec3::Y * 1.62
    }
    pub fn look(&self) -> Vec3 {
        look(self.yaw, self.pitch)
    }
    pub fn held(&self) -> Stack {
        self.inv.slots[self.inv.selected]
    }
    pub fn armor(&self) -> i32 {
        self.inv.armor_value()
    }
    pub fn hurt(&mut self, damage: i16) {
        if !self.survival || damage <= 0 || self.health <= 0 || self.hurt_time > 0 {
            return;
        }
        let value = damage as i32 * (25 - self.armor()) + self.spill;
        self.inv.damage_armor(damage as u16);
        self.spill = value % 25;
        if value >= 25 {
            self.health = (self.health as i32 - value / 25).max(0) as i16;
            self.hurt_time = 10;
        }
    }
    pub(crate) fn animate(&mut self) {
        self.hurt_time = (self.hurt_time - 1).max(0);
        if self.swing > 0.0 {
            self.swing += 0.125;
            if self.swing >= 1.0 {
                self.swing = 0.0;
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub id: i32,
    pub kind: u8,
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub health: i16,
    pub age: i32,
    pub fire: i32,
    pub air: i32,
    pub hurt_time: i32,
    pub death_time: i32,
    pub attack_time: i32,
    pub fuse: i32,
    pub owner: i32,
    pub on_ground: bool,
    pub sheared: bool,
    pub name: String,
    pub direction: i32,
    pub stack: Stack,
    pub armor: [Stack; 4],
    pub swing: f32,
    pub fall_distance: f32,
    pub stuck: IVec3,
    pub in_tile: u8,
    pub shake: i32,
    pub(crate) pickup_delay: i32,
    path: Vec<IVec3>,
    target: i32,
    wander: i32,
}

impl Entity {
    pub fn new(kind: u8, pos: Vec3) -> Self {
        Self {
            id: 0,
            kind,
            pos,
            prev_pos: pos,
            vel: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            health: match kind {
                0 | 49..=52 | 54 => 20,
                53 => 200,
                1 => 5,
                _ => 10,
            },
            age: 0,
            fire: 0,
            air: 300,
            hurt_time: 0,
            death_time: 0,
            attack_time: 0,
            fuse: if kind == 20 { 80 } else { 0 },
            owner: 0,
            on_ground: false,
            sheared: false,
            name: String::new(),
            direction: 0,
            stack: Stack::default(),
            armor: [Stack::default(); 4],
            swing: 0.0,
            fall_distance: 0.0,
            stuck: IVec3::ZERO,
            in_tile: 0,
            shake: 0,
            pickup_delay: 0,
            path: Vec::new(),
            target: 0,
            wander: 0,
        }
    }
    pub fn look(&self) -> Vec3 {
        look(self.yaw, self.pitch)
    }
    pub fn size(&self) -> (f32, f32) {
        match self.kind {
            1 => (0.25, 0.25),
            10 => (0.5, 0.5),
            20 => (0.98, 0.98),
            52 => (1.4, 0.9),
            53 => (3.6, 10.8),
            90 => (0.9, 0.9),
            91 => (0.9, 1.3),
            _ => (0.6, 1.8),
        }
    }
    pub fn center(&self) -> Vec3 {
        match self.kind {
            1 | 10 | 20 => self.pos,
            9 => {
                let (w, h, _, _) = painting(&self.name);
                let (normal, tangent) = art_basis(self.direction);
                let offset = |n| if n > 16 { 0.5 } else { 0.0 };
                self.pos
                    + Vec3::splat(0.5)
                    + normal * 0.5625
                    + tangent * offset(w)
                    + Vec3::Y * offset(h)
            }
            _ => self.pos + Vec3::Y * (self.size().1 * 0.5),
        }
    }
    pub(crate) fn half_size(&self) -> Vec3 {
        if self.kind == 9 {
            let (w, h, _, _) = painting(&self.name);
            let (n, t) = art_basis(self.direction);
            return n.abs() / 64.0 + t.abs() * (w as f32 / 32.0) + Vec3::Y * (h as f32 / 32.0);
        }
        let (w, h) = self.size();
        Vec3::new(w, h, w) * 0.5
    }
    pub(crate) fn hit(&mut self, damage: i16, source: Vec3, attacker: i32) {
        if self.hurt_time > 0 || self.health <= 0 || self.kind == 20 {
            return;
        }
        self.health = if self.kind == 9 {
            0
        } else {
            (self.health - damage).max(0)
        };
        self.hurt_time = 10;
        if attacker != 0 && attacker != self.id {
            self.target = attacker;
            self.vel *= 0.5;
            self.vel += ((self.pos - source) * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero() * 0.4;
            self.vel.y = (self.vel.y + 0.4).min(0.4);
        }
    }
}

pub(crate) fn art_basis(direction: i32) -> (Vec3, Vec3) {
    match direction {
        0 => (Vec3::NEG_Z, Vec3::NEG_X),
        1 => (Vec3::NEG_X, Vec3::Z),
        2 => (Vec3::Z, Vec3::X),
        _ => (Vec3::X, Vec3::NEG_Z),
    }
}

pub(crate) const ART: &[(&str, i32, i32, i32, i32)] = &[
    ("Kebab", 16, 16, 0, 0),
    ("Aztec", 16, 16, 16, 0),
    ("Alban", 16, 16, 32, 0),
    ("Aztec2", 16, 16, 48, 0),
    ("Bomb", 16, 16, 64, 0),
    ("Plant", 16, 16, 80, 0),
    ("Wasteland", 16, 16, 96, 0),
    ("Pool", 32, 16, 0, 32),
    ("Courbet", 32, 16, 32, 32),
    ("Sea", 32, 16, 64, 32),
    ("Sunset", 32, 16, 96, 32),
    ("Wanderer", 16, 32, 0, 64),
    ("Match", 32, 32, 0, 128),
    ("Bust", 32, 32, 32, 128),
    ("Stage", 32, 32, 64, 128),
    ("Void", 32, 32, 96, 128),
    ("SkullAndRoses", 32, 32, 128, 128),
    ("Fighters", 64, 32, 0, 96),
    ("Pointer", 64, 64, 0, 192),
];
pub fn painting(title: &str) -> (i32, i32, i32, i32) {
    let &(_, w, h, x, y) = ART.iter().find(|art| art.0 == title).unwrap_or(&ART[0]);
    (w, h, x, y)
}
