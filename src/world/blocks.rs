use super::{World, FACES, SIDES, TORCH_SUPPORT};
use crate::{generation, item, Event};
use glam::IVec3;
use std::cmp::Reverse;

fn burn(id: u8) -> (i32, i32) {
    match id {
        5 => (5, 20),
        17 => (5, 5),
        18 | 21..=36 => (30, 60),
        46 => (15, 100),
        47 => (30, 20),
        _ => (0, 0),
    }
}

impl World {
    pub(super) fn schedule(&mut self, p: IVec3, id: u8) {
        let delay = match id {
            8 | 9 => 5,
            10 | 11 => 25,
            51 => 20,
            52 | 53 => 5,
            6 | 12 | 13 | 37..=40 | 50 | 59 | 60 => 1,
            _ => return,
        };
        let i = self.index(p);
        if self.pending.insert((i, id)) {
            self.scheduled.push(Reverse((self.ticks + delay, i, id)));
        }
    }
    pub(super) fn changed(&mut self, p: IVec3, old: u8, id: u8) {
        if self.editable(p) {
            self.schedule(p, id);
        }
        for d in FACES {
            let q = p + d;
            if self.editable(q) {
                self.schedule(q, self.get(q));
            }
        }
        if old == 19 || id == 19 {
            for x in -2..=2 {
                for z in -2..=2 {
                    for y in -2..=2 {
                        let q = p + IVec3::new(x, y, z);
                        if id == 19 && self.editable(q) && matches!(self.get(q), 8 | 9) {
                            self.set(q, 0, 0);
                        }
                        if old == 19 {
                            for d in FACES {
                                if self.editable(q + d) {
                                    self.schedule(q + d, self.get(q + d));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    pub(crate) fn tick_blocks(&mut self) {
        let mut switches = Vec::new();
        for (&q, c) in &mut self.containers {
            if c.slots.len() == 3 {
                let active = c.tick();
                let id = if active { 62 } else { 61 };
                switches.push((q, id));
            }
        }
        for (q, id) in switches {
            if self.get(q) != id {
                self.set(q, id, self.meta(q));
            }
        }
        if !self.physics {
            return;
        }
        for _ in 0..200 {
            let Some(&Reverse((when, i, id))) = self.scheduled.peek() else {
                break;
            };
            if when > self.ticks {
                break;
            }
            self.scheduled.pop();
            self.pending.remove(&(i, id));
            if self.blocks[i] == id {
                self.tick_tile(self.point(i), id, false);
            }
        }
        let n = self.blocks.len();
        for _ in 0..n / 200 {
            self.random_tick = self.random_tick.wrapping_mul(3).wrapping_add(1013904223);
            let i = (self.random_tick as usize >> 2) % n;
            let id = self.blocks[i];
            if matches!(id,2|6|8|10|18|37..=40|50..=53|59|60) {
                let p = self.point(i);
                if self.editable(p) {
                    self.tick_tile(p, id, true);
                }
            }
        }
    }
    fn tick_tile(&mut self, p: IVec3, id: u8, random: bool) {
        let up = p + IVec3::Y;
        let down = p - IVec3::Y;
        let meta = self.meta(p);
        match id {
            2 => {
                let light = self.light_at(up);
                if light < 4 && item::solid(self.get(up)) && self.range(4) == 0 {
                    self.set(p, 3, 0);
                }
                if light >= 9 {
                    let q = p + IVec3::new(self.range(3) - 1, self.range(5) - 3, self.range(3) - 1);
                    if self.editable(q)
                        && self.get(q) == 3
                        && self.light_at(q + IVec3::Y) >= 4
                        && !item::solid(self.get(q + IVec3::Y))
                    {
                        self.set(q, 2, 0);
                    }
                }
            }
            6 | 37..=40 | 59 => {
                let light = self.light_at(p);
                let valid = if matches!(id, 39 | 40) {
                    light <= 13 && item::opaque(self.get(down))
                } else {
                    (light >= 8 || light >= 4 && self.sees_sky(p))
                        && if id == 59 {
                            self.get(down) == 60
                        } else {
                            matches!(self.get(down), 2 | 3 | 60)
                        }
                };
                if !valid {
                    self.drop_tile(p);
                    return;
                }
                if !random || self.light_at(up) < 9 {
                    return;
                }
                if id == 6 && self.range(5) == 0 {
                    if meta < 15 {
                        self.set(p, 6, meta + 1);
                    } else {
                        self.set(p, 0, 0);
                        let seed = self.rand() as u64;
                        if !generation::tree(self, p, seed) {
                            self.set(p, 6, 0);
                        }
                    }
                }
                if id == 59 && meta < 7 {
                    let mut rate = 1.0;
                    let (mut row, mut column, mut diagonal) = (false, false, false);
                    for x in -1..=1 {
                        for z in -1..=1 {
                            let d = IVec3::new(x, 0, z);
                            if self.get(down + d) == 60 {
                                let moisture = if self.meta(down + d) > 0 { 3.0 } else { 1.0 };
                                rate += if d == IVec3::ZERO {
                                    moisture
                                } else {
                                    moisture / 4.0
                                };
                            }
                            if self.get(p + d) == 59 && d != IVec3::ZERO {
                                row |= x == 0;
                                column |= z == 0;
                                diagonal |= x != 0 && z != 0;
                            }
                        }
                    }
                    if diagonal || row && column {
                        rate *= 0.5;
                    }
                    if self.range((100.0 / rate) as i32) == 0 {
                        self.set(p, 59, meta + 1);
                    }
                }
            }
            8..=11 => self.liquid(p, id),
            12 | 13 => {
                let mut q = p;
                while q.y > 1 && matches!(self.get(q - IVec3::Y), 0 | 8..=11 | 51) {
                    q -= IVec3::Y;
                }
                if q != p {
                    self.set(p, 0, 0);
                    self.set(q, id, 0);
                }
            }
            18 if !item::solid(self.get(down)) => {
                for x in -2..=2 {
                    for z in -2..=2 {
                        for y in -1..=0 {
                            if self.get(p + IVec3::new(x, y, z)) == 17 {
                                return;
                            }
                        }
                    }
                }
                self.drop_tile(p);
            }
            50 => {
                if meta == 0 {
                    if let Some(side) = self.torch_side(p, 0) {
                        self.set(p, id, side);
                    } else {
                        self.drop_tile(p);
                    }
                } else if meta > 5 || !item::opaque(self.get(p + TORCH_SUPPORT[meta as usize])) {
                    self.drop_tile(p);
                }
            }
            51 => self.fire_tick(p, meta),
            52 | 53 => {
                let fluid = if id == 52 { 8 } else { 10 };
                for d in SIDES {
                    if self.can_flow(p + d, fluid) {
                        self.set(p + d, fluid, 0);
                    }
                }
            }
            60 => {
                if item::solid(self.get(up)) {
                    self.set(p, 3, 0);
                    return;
                }
                if !random || self.range(5) != 0 {
                    return;
                }
                for x in -4..=4 {
                    for z in -4..=4 {
                        for y in 0..=1 {
                            if matches!(self.get(p + IVec3::new(x, y, z)), 8 | 9 | 52) {
                                self.set(p, 60, 7);
                                return;
                            }
                        }
                    }
                }
                if meta > 0 {
                    self.set(p, 60, meta - 1);
                } else if self.get(up) != 59 {
                    self.set(p, 3, 0);
                }
            }
            _ => {}
        }
    }
    pub(crate) fn torch_side(&self, p: IVec3, face: u8) -> Option<u8> {
        let side = 6 - face;
        let supports = |i: u8| item::opaque(self.get(p + TORCH_SUPPORT[i as usize]));
        if (1..=5).contains(&side) && supports(side) {
            Some(side)
        } else {
            (1..=5).find(|&i| supports(i))
        }
    }
    pub(crate) fn supports_fire(&self, p: IVec3) -> bool {
        item::opaque(self.get(p - IVec3::Y)) || FACES.iter().any(|d| burn(self.get(p + *d)).0 > 0)
    }
    fn fire_tick(&mut self, p: IVec3, age: u8) {
        if age < 15 {
            self.set(p, 51, age + 1);
            self.schedule(p, 51);
        }
        let wood = FACES.iter().any(|d| burn(self.get(p + *d)).0 > 0);
        if !wood && (age > 3 || !self.supports_fire(p))
            || age >= 15 && burn(self.get(p - IVec3::Y)).0 == 0 && self.range(4) == 0
        {
            self.set(p, 0, 0);
            return;
        }
        if self.range(24) == 0 {
            self.events
                .push(Event::Sound("fire.fire", p.as_vec3(), 1.0, 0.8));
        }
        if !wood || age <= 5 || age % 5 != 0 {
            return;
        }
        for d in FACES {
            let q = p + d;
            let old = self.get(q);
            let chance = match d.y {
                -1 => 100,
                1 => 200,
                _ => 300,
            };
            if self.editable(q) && self.range(chance) < burn(old).1 {
                let result = if self.range(2) == 0 { 51 } else { 0 };
                self.set(q, result, 0);
                if old == 46 {
                    self.prime(q, false);
                }
            }
        }
        for x in -1..=1 {
            for z in -1..=1 {
                for y in -1..=4 {
                    let q = p + IVec3::new(x, y, z);
                    if !self.editable(q) || self.get(q) != 0 {
                        continue;
                    }
                    let chance = FACES
                        .iter()
                        .map(|d| burn(self.get(q + *d)).0)
                        .max()
                        .unwrap();
                    if chance > 0 && self.range(if y > 1 { (y + 2) * 100 } else { 100 }) <= chance {
                        self.set(q, 51, 0);
                    }
                }
            }
        }
    }
    fn can_flow(&self, p: IVec3, fluid: u8) -> bool {
        if !self.editable(p) || !matches!(self.get(p), 0 | 51) {
            return false;
        }
        if fluid == 8 {
            for x in -2..=2 {
                for z in -2..=2 {
                    for y in -2..=2 {
                        if self.get(p + IVec3::new(x, y, z)) == 19 {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }
    // Finite water: drain a connected surface block, not the cell at the
    // outlet. Only source tiles and the surrounding ocean replenish the pool.
    fn liquid_donor(&mut self, start: IVec3, fluid: u8) -> Option<IVec3> {
        let source = if fluid == 8 { 52 } else { 53 };
        self.flow_seen.clear();
        self.flow_queue.clear();
        self.flow_seen.insert(start);
        self.flow_queue.push_back(start);
        let mut donor = start;
        while let Some(p) = self.flow_queue.pop_front() {
            if !self.editable(p) {
                return None;
            }
            if p.y > donor.y
                || p.y == donor.y && p.distance_squared(start) > donor.distance_squared(start)
            {
                donor = p;
            }
            for dir in SIDES.into_iter().chain([IVec3::Y]) {
                let q = p + dir;
                let id = self.get(q);
                if id == source {
                    return None;
                }
                if id & !1 == fluid && self.flow_seen.insert(q) {
                    self.flow_queue.push_back(q);
                }
            }
        }
        Some(donor)
    }
    fn liquid(&mut self, p: IVec3, id: u8) {
        let fluid = id & !1;
        for d in FACES {
            let q = p + d;
            if !self.editable(q) {
                continue;
            }
            match self.get(q) {
                8 | 9 if fluid == 10 => {
                    self.set(p, 1, 0);
                    return;
                }
                10 | 11 if fluid == 8 => {
                    self.set(q, 1, 0);
                }
                51 if fluid == 8 => {
                    self.set(q, 0, 0);
                }
                other if fluid == 10 && burn(other).0 > 0 => {
                    if self.get(q + IVec3::Y) == 0 && self.editable(q + IVec3::Y) {
                        self.set(q + IVec3::Y, 51, 0);
                    }
                }
                _ => {}
            }
        }
        let start = self.range(4) as usize;
        let outlet = std::iter::once(p - IVec3::Y)
            .chain((0..4).map(|i| p + SIDES[(start + i) % 4]))
            .find(|q| self.can_flow(*q, fluid));
        if let Some(q) = outlet {
            if let Some(donor) = self.liquid_donor(p, fluid) {
                if donor.y <= q.y && !self.can_flow(q - IVec3::Y, fluid) {
                    if id == fluid {
                        self.set(p, fluid + 1, 0);
                    }
                    return;
                }
                self.set(donor, 0, 0);
            }
            self.set(q, fluid, 0);
            if self.get(p) == fluid {
                self.schedule(p, fluid);
            }
        } else if id == fluid {
            self.set(p, fluid + 1, 0);
        }
    }
}
