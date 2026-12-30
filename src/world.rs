use crate::{item, Container, Entity, Event};
use glam::{IVec3, Vec3};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

mod blocks;

pub(crate) const FACES: [IVec3; 6] = [
    IVec3::NEG_Y,
    IVec3::Y,
    IVec3::NEG_Z,
    IVec3::Z,
    IVec3::NEG_X,
    IVec3::X,
];
pub(crate) const SIDES: [IVec3; 4] = [IVec3::NEG_Z, IVec3::Z, IVec3::NEG_X, IVec3::X];
pub(crate) const TORCH_SUPPORT: [IVec3; 6] = [
    IVec3::ZERO,
    IVec3::NEG_X,
    IVec3::X,
    IVec3::NEG_Z,
    IVec3::Z,
    IVec3::NEG_Y,
];

pub struct World {
    pub width: i32,
    pub height: i32,
    pub depth: i32,
    pub blocks: Vec<u8>,
    pub data: Vec<u8>,
    /// Low nibble: noon skylight. High nibble: light from luminous blocks.
    pub light: Vec<u8>,
    pub spawn: IVec3,
    pub spawn_yaw: f32,
    pub name: String,
    pub author: String,
    pub created: i64,
    pub survival: bool,
    pub sky_color: u32,
    pub fog_color: u32,
    pub cloud_color: u32,
    pub sky_brightness: i32,
    pub cloud_height: i32,
    pub ground_level: i32,
    pub water_level: i32,
    pub default_fluid: u8,
    pub time: i32,
    pub ticks: u64,
    pub difficulty: u8,
    pub day_cycle: bool,
    pub physics: bool,
    pub mob_griefing: bool,
    pub spawn_animals: bool,
    pub spawn_mobs: bool,
    pub keep_inventory: bool,
    pub pvp: bool,
    pub entities: Vec<Entity>,
    pub containers: HashMap<IVec3, Container>,
    pub changes: Vec<IVec3>,
    pub events: Vec<Event>,
    pub dirty: HashSet<IVec3>,
    next_id: i32,
    random: u64,
    random_tick: u32,
    heights: Vec<i32>,
    light_queue: VecDeque<usize>,
    scheduled: BinaryHeap<Reverse<(u64, usize, u8)>>,
    pending: HashSet<(usize, u8)>,
    flow_queue: VecDeque<IVec3>,
    flow_seen: HashSet<IVec3>,
}

fn opacity(id: u8) -> u8 {
    match id {
        8 | 9 => 3,
        18 => 1,
        10 | 11 | 44 | 60 => 15,
        _ if item::opaque(id) => 15,
        _ => 0,
    }
}

impl World {
    pub fn new(width: i32, height: i32, depth: i32) -> Self {
        let len = (width * height * depth) as usize;
        let created = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        Self {
            width,
            height,
            depth,
            blocks: vec![0; len],
            data: vec![0; len],
            light: vec![0; len],
            spawn: IVec3::new(width / 2, height / 2, depth / 2),
            spawn_yaw: 180.0,
            name: "A Nice World".into(),
            author: String::new(),
            created,
            survival: true,
            sky_color: 0x99ccff,
            fog_color: 0xffffff,
            cloud_color: 0xffffff,
            sky_brightness: 15,
            cloud_height: height + 2,
            ground_level: height / 2 - 2,
            water_level: height / 2,
            default_fluid: 8,
            time: 0,
            ticks: 0,
            difficulty: 2,
            day_cycle: true,
            physics: true,
            mob_griefing: true,
            spawn_animals: true,
            spawn_mobs: true,
            keep_inventory: false,
            pvp: true,
            entities: Vec::new(),
            containers: HashMap::new(),
            changes: Vec::new(),
            events: Vec::new(),
            dirty: HashSet::new(),
            next_id: 1_000_000,
            random: created as u64,
            random_tick: created as u32,
            heights: Vec::new(),
            light_queue: VecDeque::new(),
            scheduled: BinaryHeap::new(),
            pending: HashSet::new(),
            flow_queue: VecDeque::new(),
            flow_seen: HashSet::new(),
        }
    }

    pub fn seed(&mut self, seed: u64) {
        self.random = seed ^ 0x5deece66d;
        self.random_tick = self.rand();
    }

    pub(crate) fn rand(&mut self) -> u32 {
        self.random = self.random.wrapping_mul(0x5deece66d).wrapping_add(11) & ((1 << 48) - 1);
        (self.random >> 16) as u32
    }
    pub(crate) fn range(&mut self, n: i32) -> i32 {
        ((self.rand() as u64 * n as u64) >> 32) as i32
    }
    pub(crate) fn unit(&mut self) -> f32 {
        (self.rand() >> 8) as f32 / 16777216.0
    }
    pub fn spawn_entity(&mut self, mut entity: Entity) -> i32 {
        entity.id = self.next_id;
        self.next_id += 1;
        let id = entity.id;
        self.entities.push(entity);
        id
    }
    #[inline]
    pub fn contains(&self, p: IVec3) -> bool {
        (p.x as u32) < self.width as u32
            && (p.y as u32) < self.height as u32
            && (p.z as u32) < self.depth as u32
    }
    pub(crate) fn editable(&self, p: IVec3) -> bool {
        p.x > 0
            && p.y > 0
            && p.z > 0
            && p.x < self.width - 1
            && p.y < self.height - 1
            && p.z < self.depth - 1
    }
    #[inline]
    pub fn index(&self, p: IVec3) -> usize {
        ((p.y * self.depth + p.z) * self.width + p.x) as usize
    }
    pub fn point(&self, index: usize) -> IVec3 {
        let row = index as i32 / self.width;
        IVec3::new(
            index as i32 % self.width,
            row / self.depth,
            row % self.depth,
        )
    }
    #[inline]
    pub fn get(&self, p: IVec3) -> u8 {
        if self.contains(p) {
            self.blocks[self.index(p)]
        } else {
            0
        }
    }
    #[inline]
    pub fn meta(&self, p: IVec3) -> u8 {
        if self.contains(p) {
            self.data[self.index(p)]
        } else {
            0
        }
    }
    pub(crate) fn boundary_tile(&self, p: IVec3) -> u8 {
        if self.contains(p) {
            self.get(p)
        } else if p.y < self.ground_level {
            7
        } else if p.y < self.water_level {
            self.default_fluid
        } else {
            0
        }
    }
    pub(crate) fn at(&self, pos: Vec3) -> u8 {
        self.boundary_tile(pos.floor().as_ivec3())
    }

    pub fn set(&mut self, p: IVec3, id: u8, meta: u8) -> bool {
        if !self.contains(p) {
            return false;
        }
        let i = self.index(p);
        let old = self.blocks[i];
        if old == id && self.data[i] == meta {
            return false;
        }
        self.blocks[i] = id;
        self.data[i] = meta;
        if old != id {
            if matches!(old, 54 | 61 | 62) && !(matches!(old, 61 | 62) && matches!(id, 61 | 62)) {
                self.containers.remove(&p);
            }
            match id {
                54 => {
                    self.containers.entry(p).or_insert_with(Container::chest);
                }
                61 | 62 => {
                    self.containers.entry(p).or_insert_with(Container::furnace);
                }
                _ => {}
            }
        }
        // Bulk generation installs the height map only after filling the arrays.
        if self.heights.is_empty() {
            return true;
        }
        self.changes.push(p);
        self.dirty_near(p);
        if old != id {
            if opacity(old) != opacity(id) || item::emission(old) != item::emission(id) {
                self.update_column(p);
            }
            if self.physics {
                self.changed(p, old, id);
            }
        }
        true
    }

    fn dirty_near(&mut self, p: IVec3) {
        let c = p / 16;
        self.dirty.insert(c);
        for d in FACES {
            let q = p + d;
            if self.contains(q) && q / 16 != c {
                self.dirty.insert(q / 16);
            }
        }
    }
    pub fn celestial_angle(&self) -> f32 {
        if self.sky_brightness > 15 {
            0.0
        } else {
            self.time as f32 / 24000.0 - 0.15
        }
    }
    pub fn daylight(&self) -> f32 {
        ((self.celestial_angle() * std::f32::consts::TAU).cos() * 2.0 + 0.5).clamp(0.0, 1.0)
    }
    pub fn sky_light(&self) -> i32 {
        let f =
            ((self.celestial_angle() * std::f32::consts::TAU).cos() * 1.5 + 0.5).clamp(0.0, 1.0);
        (4.0 + (self.sky_brightness as f32 - 4.0) * f).clamp(4.0, 15.0) as i32
    }
    /// Packed sky and block light at the exposed part of a cell. As in
    /// Indev, a half slab blocks propagation but samples the space above.
    pub fn sample_light(&self, p: IVec3) -> u8 {
        if !self.contains(p) {
            return 15;
        }
        let i = self.index(p);
        if self.blocks[i] == 44 {
            if p.y + 1 == self.height {
                return 15;
            }
            return self.light[i + (self.width * self.depth) as usize];
        }
        self.light[i]
    }
    pub fn light_at(&self, p: IVec3) -> u8 {
        let raw = self.sample_light(p);
        (raw >> 4).max((raw & 15).saturating_sub(15 - self.sky_light() as u8))
    }
    pub fn brightness(&self, p: IVec3) -> f32 {
        let dark = 1.0 - self.light_at(p) as f32 / 15.0;
        (1.0 - dark) / (dark * 3.0 + 1.0) * 0.95 + 0.05
    }
    pub fn sees_sky(&self, p: IVec3) -> bool {
        !self.contains(p)
            || self.heights.is_empty()
            || p.y >= self.heights[(p.z * self.width + p.x) as usize]
    }

    pub fn relight(&mut self) {
        let plane = (self.width * self.depth) as usize;
        self.heights.clear();
        self.heights.resize(plane, 0);
        self.scheduled.clear();
        self.pending.clear();
        self.changes.clear();
        self.dirty.clear();
        // Seed direct skylight in a contiguous top-down scan. Only emitters and
        // the edges of shadows need to enter the flood queue, not all open sky.
        for y in (0..self.height).rev() {
            for col in 0..plane {
                let i = y as usize * plane + col;
                let id = self.blocks[i];
                let emit = item::emission(id);
                if opacity(id) > 0 && self.heights[col] == 0 {
                    self.heights[col] = y + 1;
                }
                self.light[i] = (emit << 4) | if self.heights[col] == 0 { 15 } else { 0 };
                if emit > 0 {
                    self.light_queue.push_back(i);
                }
                if matches!(id, 8 | 10 | 51..=54 | 61 | 62) {
                    let p = self.point(i);
                    match id {
                        54 => {
                            self.containers.entry(p).or_insert_with(Container::chest);
                        }
                        61 | 62 => {
                            self.containers.entry(p).or_insert_with(Container::furnace);
                        }
                        _ if self.physics && self.editable(p) => self.schedule(p, id),
                        _ => {}
                    }
                }
            }
        }
        for z in 0..self.depth {
            for x in 0..self.width {
                let c = (z * self.width + x) as usize;
                let h = self.heights[c];
                let mut top = h;
                for d in SIDES {
                    let q = IVec3::new(x, 0, z) + d;
                    if self.contains(q) {
                        top = top.max(self.heights[self.index(q)]);
                    }
                }
                if h > 0
                    && h < self.height
                    && opacity(self.blocks[c + (h - 1) as usize * plane]) < 15
                {
                    top = top.max(h + 1);
                }
                for y in h..top {
                    self.light_queue.push_back(c + y as usize * plane);
                }
            }
        }
        while let Some(i) = self.light_queue.pop_front() {
            let p = self.point(i);
            let l = self.light[i];
            for d in FACES {
                let q = p + d;
                if !self.contains(q) {
                    continue;
                }
                let j = self.index(q);
                let loss = opacity(self.blocks[j]).max(1);
                let old = self.light[j];
                let sky = (old & 15).max((l & 15).saturating_sub(loss));
                let fire = (old >> 4).max((l >> 4).saturating_sub(loss));
                let next = sky | (fire << 4);
                if next != old {
                    self.light[j] = next;
                    self.light_queue.push_back(j);
                }
            }
        }
    }

    fn update_column(&mut self, p: IVec3) {
        let col = (p.z * self.width + p.x) as usize;
        let old_height = self.heights[col];
        let mut h = old_height;
        if p.y >= old_height && opacity(self.get(p)) > 0 {
            h = p.y + 1;
        }
        if p.y == old_height - 1 {
            while h > 0 && opacity(self.get(IVec3::new(p.x, h - 1, p.z))) == 0 {
                h -= 1;
            }
        }
        self.heights[col] = h;
        self.light_queue.push_back(self.index(p));
        for y in h.min(old_height)..h.max(old_height) {
            if y != p.y {
                self.light_queue
                    .push_back(self.index(IVec3::new(p.x, y, p.z)));
            }
        }
        // Relax both channels, allowing darkness to propagate when a light is removed.
        while let Some(i) = self.light_queue.pop_front() {
            let p = self.point(i);
            let loss = opacity(self.blocks[i]).max(1);
            let mut sky = if self.sees_sky(p) { 15 } else { 0 };
            let mut fire = item::emission(self.blocks[i]);
            if loss < 15 {
                for d in FACES {
                    let q = p + d;
                    if !self.contains(q) {
                        continue;
                    }
                    let light = self.light[self.index(q)];
                    sky = sky.max((light & 15).saturating_sub(loss));
                    fire = fire.max((light >> 4).saturating_sub(loss));
                }
            }
            let light = sky | (fire << 4);
            if self.light[i] != light {
                self.light[i] = light;
                self.dirty_near(p);
                // Faces beside the slab may be in a diagonally adjacent chunk.
                let below = p - IVec3::Y;
                if self.get(below) == 44 {
                    self.dirty_near(below);
                }
                for d in FACES {
                    let q = p + d;
                    if self.contains(q) && opacity(self.get(q)) < 15 {
                        self.light_queue.push_back(self.index(q));
                    }
                }
            }
        }
    }
}
