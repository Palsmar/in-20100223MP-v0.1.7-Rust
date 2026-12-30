use crate::entity::{art_basis, Dig, ART};
use crate::physics::Bounds;
use crate::world::{FACES, SIDES};
use crate::{item, Entity, Inventory, Player, Stack, Window, World};
use glam::{IVec3, Vec3};

#[derive(Clone, Debug)]
pub enum Event {
    Sound(&'static str, Vec3, f32, f32),
    Debris(IVec3, u8),
    Explosion(Vec3, f32, Vec<IVec3>),
    Collect(i32, i32),
    Hurt(i32),
}

impl Event {
    pub(crate) fn placement(pos: IVec3, id: u8) -> Self {
        Self::Sound(
            item::sound(id),
            pos.as_vec3() + 0.5,
            1.0,
            item::sound_pitch(id) * 0.8,
        )
    }

    pub(crate) fn ignite(pos: IVec3) -> Self {
        Self::Sound("fire.ignite", pos.as_vec3() + 0.5, 1.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    /// Target, face, stage (start, hold, cancel, finish).
    Dig(IVec3, u8, u8),
    Use(IVec3, u8),
    Attack(i32),
    Drop,
    Select(usize),
    Swing,
    Inventory,
    Click(i16, bool, bool),
    Close,
    Creative(usize, Stack),
    CreativeDrop(Stack),
    Respawn,
}

impl World {
    pub fn tick(&mut self, players: &mut [&mut Player]) {
        self.ticks += 1;
        if self.day_cycle {
            self.time = (self.time + 1) % 24000;
        }
        self.tick_blocks();
        for p in players.iter_mut() {
            if p.remote {
                p.animate();
            }
            if p.health > 0 {
                self.player_tick(p);
                if let Some(d) = p.dig.filter(|d| d.finishing) {
                    self.dig(p, d.pos, 0, 3);
                }
            }
            if p.remote {
                p.prev_pos = p.pos;
            }
            let close = if let Some(window) = &mut p.window {
                window.refresh(&self.containers);
                !self.window_valid(window, p.pos)
            } else {
                false
            };
            if close {
                self.close(p);
            }
        }
        if self.survival && !players.is_empty() {
            self.spawn_mobs(players);
        }
        self.tick_entities(players);
        for p in players.iter_mut() {
            if p.hurt_time == 10 {
                self.events.push(Event::Hurt(p.id));
                self.events
                    .push(Event::Sound("random.hurt", p.pos, 1.0, 1.0));
            }
            if p.health <= 0 && !p.dead {
                p.dead = true;
                self.close(p);
                if !self.keep_inventory {
                    for slot in p.inv.slots.iter_mut().chain(&mut p.inv.armor) {
                        if !slot.empty() {
                            self.drop_stack(p.pos + Vec3::Y, std::mem::take(slot));
                        }
                    }
                }
            }
        }
    }
    fn player_tick(&mut self, p: &mut Player) {
        if !p.survival {
            p.fire = 0;
            p.air = 300;
            return;
        }
        let feet = self.at(p.pos + Vec3::Y * 0.1);
        let head = self.at(p.eye());
        if matches!(feet, 8 | 9) {
            if p.fire > 0 {
                self.events
                    .push(Event::Sound("random.fizz", p.pos, 0.7, 1.6));
            }
            p.fire = 0;
            p.fall_distance = 0.0;
        } else {
            p.fall_distance += (p.prev_pos.y - p.pos.y).max(0.0);
            if p.on_ground {
                let damage = (p.fall_distance - 3.0).ceil() as i16;
                if damage > 0 {
                    p.hurt(damage);
                }
                p.fall_distance = 0.0;
                let below = (p.pos - Vec3::Y * 0.2).floor().as_ivec3();
                if self.mob_griefing
                    && self.get(below) == 60
                    && p.pos.distance_squared(p.prev_pos) > 0.01
                    && self.range(8) == 0
                {
                    self.set(below, 3, 0);
                }
            }
        }
        if matches!(head, 8 | 9) {
            p.air -= 1;
            if p.air <= -20 {
                p.air = 0;
                p.hurt(2);
            }
        } else {
            p.air = 300;
        }
        if p.fire > 0 {
            if p.fire % 20 == 0 {
                p.hurt(1);
            }
            p.fire -= 1;
        }
        if matches!(feet, 10 | 11) || matches!(head, 10 | 11) {
            p.hurt(10);
            p.fire = 600;
        }
        if feet == 51 || head == 51 {
            p.hurt(1);
            p.fire = p.fire.max(300);
        }
        if p.pos.y < -64.0 {
            p.hurt(10);
        }
        if p.health > 0 && self.difficulty == 0 && self.ticks % 20 == 0 {
            p.health = (p.health + 1).min(20);
        }
    }
    pub fn respawn(&mut self, p: &mut Player, keep_inventory: bool) {
        self.close(p);
        let mut fresh = Player::new(&p.name, self);
        fresh.id = p.id;
        fresh.remote = p.remote;
        fresh.survival = p.survival;
        if keep_inventory {
            fresh.inv = std::mem::take(&mut p.inv);
        } else if p.survival != self.survival {
            fresh.inv = Inventory::new(p.survival);
        }
        *p = fresh;
    }
    pub fn act(&mut self, p: &mut Player, action: Action) {
        if p.health <= 0 && !matches!(action, Action::Respawn | Action::Close) {
            return;
        }
        match action {
            Action::Respawn if p.health <= 0 => self.respawn(p, self.keep_inventory),
            Action::Select(slot) if slot < 9 => {
                p.inv.selected = slot;
            }
            Action::Swing => p.swing = 0.01,
            Action::Dig(q, face, status) => self.dig(p, q, face, status),
            Action::Attack(id) => self.attack(p, id),
            Action::Use(q, face) => self.use_item(p, q, face),
            Action::Drop => {
                let s = p.inv.slots[p.inv.selected].take(1);
                self.toss(p, s);
            }
            Action::Inventory if p.window.is_none() => p.window = Some(Window::inventory()),
            Action::Click(slot, right, shift) => {
                if let Some(window) = &mut p.window {
                    if !self.window_valid(window, p.pos) {
                        self.close(p);
                        return;
                    }
                    window.refresh(&self.containers);
                    let drops = window.click(&mut p.inv, slot, right, shift);
                    window.sync(&mut self.containers);
                    for stack in drops {
                        self.toss(p, stack);
                    }
                }
            }
            Action::Close => self.close(p),
            Action::Creative(slot, s) if !p.survival && slot < 9 && valid_stack(s) => {
                p.inv.slots[slot] = s
            }
            Action::CreativeDrop(s) if !p.survival && valid_stack(s) => self.toss(p, s),
            _ => {}
        }
    }
    fn window_valid(&self, w: &Window, pos: Vec3) -> bool {
        let Some(q) = w.pos else {
            return true;
        };
        q.as_vec3().distance_squared(pos) <= 64.0
            && matches!((w.kind, self.get(q)), (0, 54) | (1, 58) | (2, 61 | 62))
    }
    fn close(&mut self, p: &mut Player) {
        if let Some(mut w) = p.window.take() {
            for s in w.close(&mut p.inv) {
                self.toss(p, s);
            }
        }
    }
    fn toss(&mut self, p: &Player, s: Stack) {
        if s.empty() {
            return;
        }
        let mut item = Entity::new(1, p.eye() - Vec3::Y * 0.3);
        item.stack = s;
        item.vel = p.look() * 0.3 + Vec3::Y * 0.1;
        item.pickup_delay = 40;
        self.spawn_entity(item);
    }
    pub(crate) fn drop_stack(&mut self, pos: Vec3, stack: Stack) {
        if stack.empty() {
            return;
        }
        let mut item = Entity::new(1, pos);
        item.stack = stack;
        item.vel = Vec3::new(self.unit() * 0.2 - 0.1, 0.2, self.unit() * 0.2 - 0.1);
        item.pickup_delay = 10;
        self.spawn_entity(item);
    }
    pub(crate) fn drop_tile(&mut self, pos: IVec3) {
        self.remove_tile(pos, true);
    }
    pub(crate) fn remove_tile(&mut self, pos: IVec3, drops: bool) {
        let id = self.get(pos);
        let meta = self.meta(pos);
        let center = pos.as_vec3() + Vec3::splat(0.5);
        if let Some(c) = self.containers.remove(&pos) {
            for stack in c.slots {
                self.drop_stack(center, stack);
            }
        }
        self.set(pos, 0, 0);
        if drops {
            for stack in item::drops(id, meta, self.rand()) {
                self.drop_stack(center, stack);
            }
        }
    }
    fn dig(&mut self, p: &mut Player, q: IVec3, face: u8, stage: u8) {
        if stage == 2 {
            p.dig = None;
            p.mining = 0.0;
            return;
        }
        if !self.editable(q) || q.as_vec3().distance_squared(p.eye()) > 49.0 || face >= 6 {
            return;
        }
        let id = self.get(q);
        if stage == 0 {
            let outside = q + FACES[face as usize];
            if self.get(outside) == 51 {
                self.set(outside, 0, 0);
                self.events
                    .push(Event::Sound("random.fizz", outside.as_vec3(), 0.5, 2.0));
            }
            p.dig = Some(Dig {
                pos: q,
                id,
                start: self.ticks,
                finishing: false,
            });
            p.mining = 0.0;
            p.swing = 0.01;
        }
        let Some(d) = p.dig else {
            return;
        };
        if d.pos != q || d.id != id || matches!(id, 0 | 7..=11 | 51) {
            p.dig = None;
            p.mining = 0.0;
            return;
        }
        let elapsed = (self.ticks - d.start) as f32;
        let tool = p.held().id;
        if p.survival {
            let mut strength = item::strength(id, tool);
            if item::harvest(id, tool) {
                if !p.on_ground {
                    strength *= 0.2;
                }
                if matches!(self.at(p.eye()), 8 | 9) {
                    strength *= 0.2;
                }
            }
            p.mining = strength * (elapsed + 1.0);
            if p.mining < 1.0 && !(stage == 3 && p.mining >= 0.7) {
                if stage == 3 {
                    p.dig = Some(Dig {
                        finishing: true,
                        ..d
                    });
                }
                if (self.ticks - d.start) % 4 == 0 {
                    self.events.push(Event::Sound(
                        item::sound(id),
                        q.as_vec3(),
                        0.25,
                        item::sound_pitch(id) * 0.5,
                    ));
                }
                return;
            }
            p.inv.slots[p.inv.selected].wear(item::mining_wear(tool));
        }
        p.dig = None;
        p.mining = 0.0;
        self.remove_tile(q, p.survival && item::harvest(id, tool));
        if id == 46 && p.survival {
            self.prime(q, false);
        }
        self.events.push(Event::Debris(q, id));
        self.events.push(Event::Sound(
            item::break_sound(id),
            q.as_vec3(),
            1.0,
            item::sound_pitch(id) * 0.8,
        ));
    }
    fn attack(&mut self, p: &mut Player, id: i32) {
        p.swing = 0.01;
        let Some(e) = self.entities.iter_mut().find(|e| e.id == id) else {
            return;
        };
        if e.center().distance_squared(p.eye()) > 36.0 || e.health <= 0 {
            return;
        }
        let tool = p.held().id;
        e.hit(item::damage(tool), p.pos, p.id);
        if p.survival && e.kind >= 48 {
            p.inv.slots[p.inv.selected].wear(item::attack_wear(tool));
        }
        if e.health <= 0 && (49..=54).contains(&e.kind) {
            p.score += 1;
        }
    }
    fn use_item(&mut self, p: &mut Player, q: IVec3, face: u8) {
        let slot = p.inv.selected;
        let held = p.held().id;
        if face != 255 {
            if face >= 6 || !self.contains(q) || q.as_vec3().distance_squared(p.eye()) > 49.0 {
                return;
            }
            let id = self.get(q);
            let target = q + FACES[face as usize];
            if matches!(id, 54 | 58 | 61 | 62) && p.window.is_none() {
                if id == 54 {
                    for d in SIDES.into_iter().chain([IVec3::ZERO]) {
                        if self.get(q + d) == 54 && item::opaque(self.get(q + d + IVec3::Y)) {
                            return;
                        }
                    }
                }
                let kind = match id {
                    54 => 0,
                    58 => 1,
                    _ => 2,
                };
                p.window = Some(Window::open(kind, q, &self.containers));
                p.swing = 0.01;
                return;
            }
            if self.editable(target) {
                let mut consume = false;
                let mut wear = false;
                match held {
                    1..=62 => {
                        consume = self.place(p, target, held as u8, face);
                    }
                    259 if self.get(target) == 0 && self.supports_fire(target) => {
                        self.set(target, 51, 0);
                        self.events.push(Event::ignite(target));
                        wear = true;
                    }
                    290..=294
                        if self.editable(q)
                            && (id == 3 || id == 2 && !item::solid(self.get(q + IVec3::Y))) =>
                    {
                        self.set(q, 60, 0);
                        self.events.push(Event::placement(q, 60));
                        if id == 2 && self.range(8) == 0 {
                            self.drop_stack(
                                q.as_vec3() + Vec3::new(0.5, 1.2, 0.5),
                                Stack::new(295, 1),
                            );
                        }
                        wear = true;
                    }
                    295 if face == 1 && id == 60 && self.get(target) == 0 => {
                        consume = self.set(target, 59, 0)
                    }
                    321 if face >= 2 => consume = self.hang_art(q, face),
                    _ => {}
                }
                if consume || wear {
                    p.swing = 0.01;
                }
                if p.survival {
                    if consume {
                        p.inv.slots[slot].take(1);
                    }
                    if wear {
                        p.inv.slots[slot].wear(1);
                    }
                }
            }
        }
        let heal = item::food(held);
        if heal > 0 {
            p.health = (p.health + heal).min(20);
            if p.survival {
                p.inv.slots[slot].take(1);
                if held == 282 {
                    p.inv.slots[slot] = Stack::new(281, 1);
                }
            }
        } else if held == 261 && (!p.survival || p.inv.consume(262)) {
            self.arrow(
                p.id,
                p.eye() + p.look() * 0.2 - Vec3::Y * 0.1,
                p.look(),
                1.5,
                1.0,
            );
        }
    }
    pub(crate) fn placement_site(&self, target: IVec3, id: u8) -> Option<(IVec3, u8)> {
        if !matches!(self.get(target), 0 | 8..=11 | 51) {
            return None;
        }
        let below = target - IVec3::Y;
        if id == 44 && self.get(below) == 44 && self.editable(below) {
            Some((below, 43))
        } else {
            Some((target, id))
        }
    }

    fn place(&mut self, p: &Player, target: IVec3, id: u8, face: u8) -> bool {
        let Some((target, id)) = self.placement_site(target, id) else {
            return false;
        };
        let ground = self.get(target - IVec3::Y);
        let mut meta = 0;
        match id {
            6 | 37 | 38 if !matches!(ground, 2 | 3 | 60) => return false,
            39 | 40 if !item::opaque(ground) => return false,
            50 => {
                let Some(side) = self.torch_side(target, face) else {
                    return false;
                };
                meta = side;
            }
            51 if !self.supports_fire(target) => return false,
            54 => {
                let mut chests = 0;
                for d in SIDES {
                    if self.get(target + d) == 54 {
                        chests += 1;
                        if chests > 1 || SIDES.iter().any(|side| self.get(target + d + *side) == 54)
                        {
                            return false;
                        }
                    }
                }
            }
            59 if ground != 60 => return false,
            61 | 62 => meta = [2, 5, 3, 4][((p.yaw / 90.0).round() as i32 & 3) as usize],
            _ => {}
        }
        if item::solid(id) {
            let b = Bounds::block(target, id, meta);
            if b.intersects(Bounds::body(p.pos, 0.6, 1.8))
                || self.entities.iter().any(|e| {
                    e.health > 0
                        && !matches!(e.kind, 1 | 9 | 10)
                        && b.intersects(Bounds::entity(e, 0.0))
                })
            {
                return false;
            }
        }
        if !self.set(target, id, meta) {
            return false;
        }
        self.events.push(Event::placement(target, id));
        true
    }
    fn hang_art(&mut self, p: IVec3, face: u8) -> bool {
        let mut e = Entity::new(9, p.as_vec3());
        e.direction = match face {
            2 => 0,
            4 => 1,
            3 => 2,
            _ => 3,
        };
        e.yaw = e.direction as f32 * 90.0;
        let mut selected = None;
        let mut n = 0;
        for &(name, ..) in ART {
            e.name.clear();
            e.name.push_str(name);
            if self.art_supported(&e) {
                n += 1;
                if self.range(n) == 0 {
                    selected = Some(name);
                }
            }
        }
        let Some(name) = selected else {
            return false;
        };
        e.name = name.into();
        self.spawn_entity(e);
        true
    }
    pub(crate) fn art_supported(&self, e: &Entity) -> bool {
        let (normal, tangent) = art_basis(e.direction);
        let (w, h, _, _) = crate::entity::painting(&e.name);
        let origin = e.center() - normal * 0.5625;
        for x in 0..w / 16 {
            for y in 0..h / 16 {
                let q = (origin
                    + tangent * (x as f32 + 0.5 - w as f32 / 32.0)
                    + Vec3::Y * (y as f32 + 0.5 - h as f32 / 32.0))
                    .floor()
                    .as_ivec3();
                if !item::solid(self.get(q)) || item::solid(self.get(q + normal.as_ivec3())) {
                    return false;
                }
            }
        }
        let b = Bounds::entity(e, -0.005);
        !self.entities.iter().any(|other| {
            other.kind == 9 && e.id != other.id && b.intersects(Bounds::entity(other, 0.0))
        })
    }
}

fn valid_stack(s: Stack) -> bool {
    s.empty()
        || (matches!(s.id,1..=62|256..=321)
            && s.count <= item::max_stack(s.id)
            && s.damage <= item::durability(s.id))
}
