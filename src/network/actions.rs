use super::{block_change, center, invalid, Client};
use crate::{item, Action, Event, Inventory, Packet, Player, Stack, Window, World};
use glam::IVec3;
use std::io;

#[derive(Clone, Copy)]
pub(super) struct Digging {
    pub pos: IVec3,
    pub id: u8,
    face: u8,
    start: u64,
}

struct Placement {
    pos: IVec3,
    id: u8,
    held: u16,
    confirmed: bool,
    expires: u64,
}

#[derive(Default)]
pub(super) struct Placements {
    requests: Vec<Placement>,
    painting: Option<(IVec3, u64)>,
}

impl Placements {
    fn request(&mut self, w: &World, q: IVec3, face: u8, held: Stack, tick: u64) {
        let Some(&offset) = crate::world::FACES.get(face as usize) else {
            return;
        };
        let target = q + offset;
        let clicked = w.get(q);
        if held.empty() || !w.editable(target) || matches!(clicked, 54 | 58 | 61 | 62) {
            return;
        }
        let site = match held.id {
            1..=62 => w.placement_site(target, held.id as u8),
            259 if w.get(target) == 0 => Some((target, 51)),
            290..=294 if matches!(clicked, 2 | 3) => Some((q, 60)),
            295 if face == 1 && clicked == 60 => Some((target, 59)),
            321 if face >= 2 => {
                self.painting = Some((q, tick + 100));
                None
            }
            _ => None,
        };
        if let Some((pos, id)) = site {
            self.requests.push(Placement {
                pos,
                id,
                held: held.id,
                confirmed: false,
                expires: tick + 100,
            });
        }
    }

    pub(super) fn expire(&mut self, tick: u64) {
        self.requests.retain(|p| p.expires > tick);
        self.painting = self.painting.filter(|&(_, expires)| expires > tick);
    }

    pub(super) fn painted(&mut self, pos: IVec3) -> bool {
        self.painting.take_if(|(q, _)| *q == pos).is_some()
    }

    // Java sends the clicked and adjacent tiles even on rejection, but no
    // placement sound. Consume the correction even when it didn't change a tile.
    pub(super) fn block(&mut self, w: &mut World, pos: IVec3, id: u8) -> bool {
        let mut matched = false;
        let mut placed = false;
        self.requests.retain_mut(|p| {
            if p.pos != pos {
                return true;
            }
            if p.confirmed {
                return id == p.id;
            }
            if matched {
                return true;
            }
            matched = true;
            if id != p.id || w.get(pos) == id {
                return false;
            }
            p.confirmed = true;
            placed = true;
            match p.held {
                259 => w.events.push(Event::ignite(pos)),
                295 => (), // Planting seeds is silent in singleplayer.
                _ => w.events.push(Event::placement(pos, id)),
            }
            true
        });
        placed
    }

    // The Rust server also broadcasts type 2 to the placer after the block.
    // Other players' explicit effects must still be audible.
    pub(super) fn sound(&mut self, w: &mut World, pos: IVec3) {
        let id = w.get(pos);
        if let Some(i) = self
            .requests
            .iter()
            .position(|p| p.confirmed && p.pos == pos && p.id == id)
        {
            self.requests.remove(i);
        } else if id != 0 {
            w.events.push(Event::placement(pos, id));
        }
    }
}

pub(super) struct PendingClick {
    id: u8,
    uid: i16,
    before: Inventory,
    slots: Vec<Stack>,
}

impl Client {
    pub(super) fn sync_selected(&mut self, p: &Player) {
        if self.selected != p.inv.selected {
            self.selected = p.inv.selected;
            self.conn.send(Packet::Switch(self.selected as i16));
        }
    }

    pub fn action(&mut self, w: &mut World, p: &mut Player, action: Action) {
        if p.health <= 0 && !matches!(action, Action::Respawn | Action::Close) {
            return;
        }
        if let Action::Select(slot @ 0..=8) = action {
            p.inv.selected = slot;
        }
        self.sync_selected(p);
        match action {
            Action::Swing => {
                p.swing = 0.01;
                self.conn.send(Packet::Arm(p.id, 1));
            }
            Action::Attack(target) => {
                p.swing = 0.01;
                self.conn.send(Packet::UseEntity(p.id, target, 1));
            }
            Action::Dig(q, face, stage) => self.dig(w, p, q, face, stage),
            Action::Use(q, face) => {
                let tile = if face == 255 {
                    IVec3::new(-1, 255, -1)
                } else {
                    q
                };
                let held = p.held();
                self.conn.send(Packet::Place(tile, face, held));
                // The server replies with both tile changes and the actual held
                // slot. Do not spend items on a rejected/protected placement.
                if face != 255 {
                    self.placements.request(w, q, face, held, self.ticks);
                }
            }
            Action::Drop => self.conn.send(Packet::Dig(4, IVec3::ZERO, 0)),
            Action::Respawn if self.can_respawn => self.conn.send(Packet::Revive(false, -1)),
            Action::Inventory if p.window.is_none() => p.window = Some(self.inventory.clone()),
            Action::Click(slot, right, shift) => {
                let Some(win) = p.window.as_mut() else { return };
                if self.pending.len() >= 128 {
                    return;
                }
                self.transaction = self.transaction.wrapping_add(1);
                let old = win.get(&p.inv, slot);
                self.pending.push_back(PendingClick {
                    id: win.id,
                    uid: self.transaction,
                    before: p.inv.clone(),
                    slots: win.slots.clone(),
                });
                win.click(&mut p.inv, slot, right, shift);
                self.conn.send(Packet::Click(
                    win.id,
                    slot,
                    right as u8,
                    self.transaction,
                    shift,
                    old,
                ));
            }
            Action::Close => {
                if let Some(win) = p.window.take() {
                    self.conn.send(Packet::Close(win.id));
                    self.closed(p);
                }
            }
            Action::Creative(slot @ 0..=8, stack) if !p.survival => {
                p.inv.slots[slot] = stack;
                self.conn.send(Packet::Creative(36 + slot as i16, stack));
            }
            Action::CreativeDrop(stack) if !p.survival && !stack.empty() => {
                self.conn.send(Packet::Creative(-1, stack))
            }
            _ => (),
        }
    }

    fn dig(&mut self, w: &mut World, p: &mut Player, q: IVec3, face: u8, stage: u8) {
        if stage == 2 || self.digging.is_some_and(|d| d.pos != q) {
            if let Some(d) = self.digging.take() {
                self.conn.send(Packet::Dig(1, d.pos, d.face));
            }
            p.mining = 0.0;
        }
        if stage == 2 || face > 5 || self.hit_delay > 0 && stage == 1 {
            return;
        }
        let id = w.get(q);
        if id == 0 {
            return;
        }
        let start = stage == 0 || self.digging.is_none();
        if start {
            self.conn.send(Packet::Dig(0, q, face));
            p.swing = 0.01;
            p.mining = 0.0;
            self.digging = Some(Digging {
                pos: q,
                face,
                id,
                start: w.ticks,
            });
        }
        let Some(d) = self.digging else { return };
        if d.id != id || matches!(id, 7..=11 | 51) {
            self.digging = None;
            p.mining = 0.0;
            return;
        }
        if p.survival {
            let tool = p.held().id;
            let mut strength = item::strength(id, tool);
            if item::harvest(id, tool) {
                if !p.on_ground {
                    strength *= 0.2;
                }
                if matches!(w.get(p.eye().floor().as_ivec3()), 8 | 9) {
                    strength *= 0.2;
                }
            }
            let elapsed = w.ticks - d.start;
            p.mining = strength * (elapsed + 1) as f32;
            if p.mining < 1.0 && stage != 3 {
                if elapsed % 4 == 0 {
                    w.events.push(Event::Sound(
                        item::sound(id),
                        center(q),
                        0.25,
                        item::sound_pitch(id) * 0.5,
                    ));
                }
                return;
            }
            // Instant breaks are completed by the start packet itself.
            if !start || stage == 3 {
                self.conn.send(Packet::Dig(2, q, face));
            }
        }
        self.digging = None;
        self.hit_delay = 5;
        p.mining = 0.0;
        block_change(w, q, 0, 0);
        w.events.push(Event::Debris(q, id));
        w.events.push(Event::Sound(
            item::break_sound(id),
            center(q),
            1.0,
            item::sound_pitch(id) * 0.8,
        ));
    }

    pub(super) fn reset_actions(&mut self, p: &mut Player) {
        self.digging = None;
        self.placements.requests.clear();
        self.hit_delay = 0;
        p.mining = 0.0;
        p.swing = 0.0;
        // Don't carry an unacknowledged chest or cursor move into the new level.
        if let Some(click) = self.pending.pop_front() {
            p.inv.slots = click.before.slots;
            p.inv.armor = click.before.armor;
        }
        p.window = None;
        self.closed(p);
    }

    fn closed(&mut self, p: &mut Player) {
        self.pending.clear();
        self.inventory.slots.fill(Stack::default());
        p.inv.cursor = Stack::default();
    }

    pub(super) fn window_packet(&mut self, p: &mut Player, packet: Packet) -> io::Result<()> {
        use Packet::*;
        match packet {
            Open(id, kind, title, size) => {
                if kind > 2 {
                    return Err(invalid("Invalid window type"));
                }
                self.pending.clear();
                p.window = Some(Window::remote(id, kind, title, size as usize));
                p.swing = 0.01;
            }
            Close(id) if p.window.as_ref().is_some_and(|win| win.id == id) => {
                p.window = None;
                self.closed(p);
            }
            Slot(255, _, item) => p.inv.cursor = item,
            Slot(id, ..) | Items(id, ..) => {
                let win = match p.window.as_mut() {
                    Some(win) if win.id == id => win,
                    _ if id == 0 => &mut self.inventory,
                    _ => return Ok(()),
                };
                match packet {
                    Slot(_, slot, item) => win.set(&mut p.inv, slot, item),
                    Items(_, items) => {
                        for (index, item) in items.into_iter().enumerate() {
                            win.set(&mut p.inv, index as i16, item);
                        }
                    }
                    _ => unreachable!(),
                }
            }
            Progress(id, bar, value) => {
                if let Some(win) = p.window.as_mut().filter(|win| win.id == id) {
                    match bar {
                        0 => win.cook = value as i32,
                        1 => win.burn = value as i32,
                        2 => win.fuel = value as i32,
                        _ => (),
                    }
                }
            }
            Transaction(id, uid, accepted) => {
                if let Some(index) = self.pending.iter().position(|c| c.uid == uid && c.id == id) {
                    let click = self.pending.remove(index).unwrap();
                    if !accepted {
                        // Later clicks depended on this one and the server ignores
                        // them while locked. The authoritative Items follows.
                        self.pending.truncate(index);
                        if let Some(win) = p.window.as_mut().filter(|win| win.id == id) {
                            win.slots = click.slots;
                            let selected = p.inv.selected;
                            p.inv = click.before;
                            p.inv.selected = selected;
                        }
                    }
                }
                if !accepted {
                    self.conn.send(Packet::Transaction(id, uid, true));
                }
            }
            _ => (),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_needs_a_matching_change_and_plays_once() {
        let mut w = World::new(8, 8, 8);
        let mut placements = Placements::default();
        let q = IVec3::splat(3);
        let dest = q + IVec3::X;
        w.set(q, 1, 0);
        placements.request(&w, q, 5, Stack::new(42, 1), 0);
        assert!(!placements.block(&mut w, q, 1));
        assert!(w.events.is_empty());

        // Java may repeat the changed tile. Rust follows it with Sound(2).
        assert!(placements.block(&mut w, dest, 42));
        block_change(&mut w, dest, 42, 0);
        assert!(!placements.block(&mut w, dest, 42));
        assert!(matches!(
            w.events.as_slice(),
            [Event::Sound("step.stone", pos, 1.0, pitch)]
                if *pos == center(dest) && *pitch == 1.5 * 0.8
        ));
        w.events.clear();
        placements.sound(&mut w, dest);
        assert!(w.events.is_empty());

        // Unsolicited changes are silent, but remote effects are not.
        placements.block(&mut w, dest, 5);
        block_change(&mut w, dest, 5, 0);
        assert!(w.events.is_empty());
        placements.sound(&mut w, dest);
        assert!(matches!(
            w.events.as_slice(),
            [Event::Sound("step.wood", _, 1.0, 0.8)]
        ));
    }

    #[test]
    fn rejected_placement_cannot_sound_on_a_later_update() {
        let mut w = World::new(8, 8, 8);
        let mut placements = Placements::default();
        let q = IVec3::splat(3);
        let dest = q + IVec3::Y;
        w.set(q, 1, 0);
        for correction in [0, 9] {
            placements.request(&w, q, 1, Stack::new(5, 1), 0);
            assert!(!placements.block(&mut w, dest, correction));
            assert!(!placements.block(&mut w, dest, 5));
        }
        assert!(w.events.is_empty());
    }

    #[test]
    fn merged_slab_sounds_at_the_changed_slab() {
        let mut w = World::new(8, 8, 8);
        let mut placements = Placements::default();
        let q = IVec3::splat(3);
        w.set(q, 44, 0);
        placements.request(&w, q, 1, Stack::new(44, 1), 0);
        placements.block(&mut w, q, 43);
        placements.block(&mut w, q + IVec3::Y, 0);
        assert!(matches!(
            w.events.as_slice(),
            [Event::Sound("step.stone", pos, 1.0, 0.8)] if *pos == center(q)
        ));
    }
}
