use glam::IVec3;
use std::collections::HashMap;

use super::{burn_time, crafting::craft, max_stack, Inventory, Stack};

#[derive(Clone, Debug, Default)]
pub struct Container {
    pub slots: Vec<Stack>,
    pub burn: i32,
    pub cook: i32,
    pub fuel: i32,
}

impl Container {
    pub fn chest() -> Self {
        Self {
            slots: vec![Stack::default(); 27],
            ..Self::default()
        }
    }

    pub fn furnace() -> Self {
        Self {
            slots: vec![Stack::default(); 3],
            ..Self::default()
        }
    }

    // Return the state of the fire, not whether the input is cooking: once lit,
    // a furnace keeps consuming its current fuel even with the input removed.
    pub fn tick(&mut self) -> bool {
        let [input, fuel, output] = self.slots.as_mut_slice() else {
            return false;
        };
        if self.burn > 0 {
            self.burn -= 1;
        }
        let result = match input.id {
            15 => 265,
            14 => 266,
            56 => 264,
            12 => 20,
            319 => 320,
            4 => 1,
            _ => 0,
        };
        // TileEntityFurnace uses the inventory limit of 64 for its output,
        // including cooked pork, which normally cannot stack in an inventory.
        let can_smelt = result != 0
            && !input.empty()
            && (output.empty() || (output.id == result && output.count < 64));
        if self.burn == 0 && can_smelt {
            self.fuel = if fuel.empty() { 0 } else { burn_time(fuel.id) };
            self.burn = self.fuel;
            if self.burn > 0 {
                fuel.take(1);
            }
        }
        if self.burn > 0 && can_smelt {
            self.cook += 1;
            if self.cook >= 200 {
                self.cook = 0;
                input.take(1);
                if output.empty() {
                    *output = Stack::new(result, 1);
                } else {
                    output.count += 1;
                }
            }
        } else {
            self.cook = 0;
        }
        self.burn > 0
    }
}

const CHEST: u8 = 0;
const WORKBENCH: u8 = 1;
const FURNACE: u8 = 2;
const INVENTORY: u8 = 3;

#[derive(Clone, Debug)]
pub struct Window {
    pub id: u8,
    pub kind: u8,
    pub title: String,
    pub pos: Option<IVec3>,
    pub slots: Vec<Stack>,
    pub burn: i32,
    pub cook: i32,
    pub fuel: i32,
    partner: Option<IVec3>,
}

impl Window {
    pub fn inventory() -> Self {
        Self::remote(0, INVENTORY, "Inventory".into(), 9)
    }

    pub fn remote(id: u8, kind: u8, title: String, slots: usize) -> Self {
        // OpenWindowPacket reports just the nine workbench inputs. The result
        // is nevertheless protocol slot 0 in all subsequent packets.
        let size = match kind {
            CHEST if slots == 54 => 54,
            CHEST => 27,
            WORKBENCH => 10,
            FURNACE => 3,
            _ => 9,
        };
        Self {
            id,
            kind,
            title,
            pos: None,
            partner: None,
            slots: vec![Stack::default(); size],
            burn: 0,
            cook: 0,
            fuel: 0,
        }
    }

    pub fn open(kind: u8, pos: IVec3, containers: &HashMap<IVec3, Container>) -> Self {
        let mut partner = None;
        let (title, size) = match kind {
            CHEST => {
                partner = [-IVec3::X, IVec3::X, -IVec3::Z, IVec3::Z]
                    .into_iter()
                    .map(|offset| pos + offset)
                    .find(|p| containers.get(p).is_some_and(|c| c.slots.len() == 27));
                if partner.is_some() {
                    ("Large chest", 54)
                } else {
                    ("Chest", 27)
                }
            }
            WORKBENCH => ("Crafting", 10),
            FURNACE => ("Furnace", 3),
            _ => return Self::inventory(),
        };
        let mut window = Self::remote(1, kind, title.into(), size);
        window.pos = Some(pos);
        window.partner = partner;
        window.refresh(containers);
        window
    }

    // A double chest always starts with the west/north half regardless of the
    // half clicked. Keep the two original positions for the whole interaction.
    fn locations(&self) -> [Option<IVec3>; 2] {
        match (self.pos, self.partner) {
            (Some(p), Some(q)) if q.x < p.x || q.z < p.z => [Some(q), Some(p)],
            _ => [self.pos, self.partner],
        }
    }

    pub fn refresh(&mut self, containers: &HashMap<IVec3, Container>) {
        if self.pos.is_none() || self.is_crafting() {
            return;
        }
        let positions = self.locations();
        for (slots, pos) in self
            .slots
            .chunks_mut(27)
            .zip(positions.into_iter().flatten())
        {
            if let Some(c) = containers
                .get(&pos)
                .filter(|c| c.slots.len() == slots.len())
            {
                slots.copy_from_slice(&c.slots);
                if self.kind == FURNACE {
                    self.burn = c.burn;
                    self.cook = c.cook;
                    self.fuel = c.fuel;
                }
            } else {
                slots.fill(Stack::default());
            }
        }
    }

    pub fn sync(&self, containers: &mut HashMap<IVec3, Container>) {
        if self.pos.is_none() || self.is_crafting() {
            return;
        }
        for (slots, pos) in self
            .slots
            .chunks(27)
            .zip(self.locations().into_iter().flatten())
        {
            if let Some(c) = containers
                .get_mut(&pos)
                .filter(|c| c.slots.len() == slots.len())
            {
                // Progress counters belong to the ticking tile, never to the GUI.
                c.slots.copy_from_slice(slots);
            }
        }
    }

    pub fn items(&self, inv: &Inventory) -> Vec<Stack> {
        let mut items = Vec::with_capacity(self.slots.len() + 36);
        if self.kind == INVENTORY {
            items.extend_from_slice(&self.slots[..5]);
            items.extend_from_slice(&inv.armor);
        } else {
            items.extend_from_slice(&self.slots);
        }
        items.extend_from_slice(&inv.slots[9..]);
        items.extend_from_slice(&inv.slots[..9]);
        items
    }

    pub fn get(&self, inv: &Inventory, slot: i16) -> Stack {
        if slot == -1 {
            return inv.cursor;
        }
        let index = slot as usize;
        if self.kind == INVENTORY && (5..9).contains(&index) {
            inv.armor[index - 5]
        } else if index < self.slots.len() {
            self.slots[index]
        } else if index < self.slots.len() + 36 {
            inv.slots[player_index(index - self.slots.len())]
        } else {
            Stack::default()
        }
    }

    pub fn set(&mut self, inv: &mut Inventory, slot: i16, stack: Stack) {
        if slot == -1 {
            inv.cursor = stack;
            return;
        }
        let index = slot as usize;
        if index < self.slots.len() {
            self.slots[index] = stack;
            if self.kind == INVENTORY && index >= 5 {
                inv.armor[index - 5] = stack;
            } else if self.is_crafting() && index != 0 {
                self.update_result();
            }
        } else if index < self.slots.len() + 36 {
            inv.slots[player_index(index - self.slots.len())] = stack;
        }
    }

    fn is_crafting(&self) -> bool {
        matches!(self.kind, WORKBENCH | INVENTORY)
    }

    fn grid_end(&self) -> usize {
        if self.kind == WORKBENCH {
            10
        } else {
            5
        }
    }

    fn update_result(&mut self) {
        self.slots[0] = craft(&self.slots[1..self.grid_end()]);
    }

    fn output(&self, index: usize) -> bool {
        (index == 0 && self.is_crafting()) || (index == 2 && self.kind == FURNACE)
    }

    fn accepts(&self, index: usize, stack: Stack) -> bool {
        if self.kind == INVENTORY && (5..9).contains(&index) {
            return (298..=317).contains(&stack.id) && (stack.id as usize - 298) % 4 == index - 5;
        }
        !self.output(index)
    }

    fn shift(&mut self, inv: &mut Inventory, index: usize, from: &mut Stack) {
        let special = self.slots.len();
        if index < special {
            if self.kind == CHEST || self.output(index) {
                // Never consume ingredients for only a fraction of a craft.
                if self.is_crafting() {
                    let mut needed = from.count;
                    for target in &inv.slots {
                        needed = needed.saturating_sub(target.room(*from));
                        if needed == 0 {
                            break;
                        }
                    }
                    if needed > 0 {
                        return;
                    }
                }
                from.insert(&mut inv.slots, (0..36).rev().map(player_index));
            } else {
                from.insert(&mut inv.slots, (0..36).map(player_index));
            }
        } else if self.kind == CHEST {
            from.insert(&mut self.slots, 0..special);
        } else if index < special + 27 {
            from.insert(&mut inv.slots, 0..9);
        } else {
            from.insert(&mut inv.slots, 9..36);
        }
    }

    pub fn click(
        &mut self,
        inv: &mut Inventory,
        slot: i16,
        right: bool,
        shift: bool,
    ) -> Vec<Stack> {
        if slot == -999 && !inv.cursor.empty() {
            return vec![inv.cursor.take(if right { 1 } else { inv.cursor.count })];
        }
        let index = slot as usize;
        if index >= self.slots.len() + 36 {
            return Vec::new();
        }
        let old = self.get(inv, slot);
        let mut target = old;
        let crafting = self.is_crafting() && index == 0;
        if shift {
            if !target.empty() {
                self.shift(inv, index, &mut target);
            }
        } else if inv.cursor.empty() {
            let count = if right && !crafting {
                target.count.div_ceil(2)
            } else {
                target.count
            };
            inv.cursor = target.take(count);
        } else if self.accepts(index, inv.cursor) {
            if target.empty() {
                let amount = if right { 1 } else { inv.cursor.count };
                let limit = if self.kind == INVENTORY && (5..9).contains(&index) {
                    1
                } else {
                    64
                };
                target = inv.cursor.take(amount.min(limit));
            } else if target.compatible(inv.cursor) {
                let amount = if right { 1 } else { inv.cursor.count };
                target.count += inv.cursor.take(amount.min(target.room(inv.cursor))).count;
            } else if max_stack(inv.cursor.id) >= inv.cursor.count {
                std::mem::swap(&mut target, &mut inv.cursor);
            }
        } else if self.output(index)
            && !target.empty()
            && inv.cursor.compatible(target)
            && inv.cursor.room(target) >= target.count
        {
            // Output slots merge into the cursor, never in the opposite direction.
            inv.cursor.count += target.count;
            target = Stack::default();
        }
        if target != old {
            if crafting {
                let end = self.grid_end();
                for input in &mut self.slots[1..end] {
                    input.take(1);
                }
                self.update_result();
            } else {
                self.set(inv, slot, target);
            }
        }
        Vec::new()
    }

    pub fn close(&mut self, inv: &mut Inventory) -> Vec<Stack> {
        let mut drops = Vec::new();
        if !inv.cursor.empty() {
            drops.push(std::mem::take(&mut inv.cursor));
        }
        if self.is_crafting() {
            self.slots[0] = Stack::default();
            let end = self.grid_end();
            for slot in &mut self.slots[1..end] {
                if !slot.empty() {
                    drops.push(std::mem::take(slot));
                }
            }
        }
        drops
    }
}

// The protocol sends the three inventory rows followed by the hotbar, while
// Inventory stores the hotbar first.
fn player_index(index: usize) -> usize {
    (index + 9) % 36
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn furnace_refuels_mid_recipe_and_stops_when_blocked() {
        let mut c = Container::furnace();
        c.slots[0] = Stack::new(15, 2);
        c.slots[1] = Stack::new(280, 3);
        c.slots[2] = Stack::new(265, 63);
        for _ in 0..200 {
            assert!(c.tick());
        }
        assert_eq!(
            c.slots,
            [Stack::new(15, 1), Stack::new(280, 1), Stack::new(265, 64)]
        );
        assert!(!c.tick());
        assert_eq!(c.slots[1].count, 1);
        c.slots[2].take(1);
        assert!(c.tick());
        assert_eq!((c.burn, c.cook, c.fuel), (100, 1, 100));
        c.slots[0].take(1);
        assert!(c.tick());
        assert_eq!((c.burn, c.cook), (99, 0));
    }

    #[test]
    fn opening_either_half_preserves_order_and_changes() {
        let mut containers = HashMap::from([
            (IVec3::ZERO, Container::chest()),
            (IVec3::Z, Container::chest()),
            (IVec3::X, Container::furnace()),
        ]);
        let mut inv = Inventory::default();
        let mut south = Window::open(CHEST, IVec3::Z, &containers);
        let mut north = Window::open(CHEST, IVec3::ZERO, &containers);
        inv.cursor = Stack::new(5, 5);
        south.click(&mut inv, 27, false, false);
        south.sync(&mut containers);
        north.refresh(&containers);
        assert_eq!(north.get(&inv, 27), Stack::new(5, 5));
        assert!(containers[&IVec3::ZERO].slots[0].empty());
        north.click(&mut inv, 27, false, true);
        assert_eq!(inv.slots[8], Stack::new(5, 5));
        north.sync(&mut containers);
        assert!(containers[&IVec3::Z].slots[0].empty());
    }

    #[test]
    fn craft_takes_whole_result_and_closing_drops_only_inputs_and_cursor() {
        let mut w = Window::inventory();
        let mut inv = Inventory::default();
        w.set(&mut inv, 4, Stack::new(17, 3));
        w.click(&mut inv, 0, true, false);
        assert_eq!(inv.cursor, Stack::new(5, 4));
        w.click(&mut inv, 0, false, false);
        assert_eq!(inv.cursor, Stack::new(5, 8));
        assert_eq!(w.close(&mut inv), [Stack::new(5, 8), Stack::new(17, 1)]);
        assert!(w.close(&mut inv).is_empty());
    }

    #[test]
    fn insufficient_room_keeps_shift_craft_atomic() {
        let mut w = Window::remote(4, WORKBENCH, "Crafting".into(), 9);
        let mut inv = Inventory::default();
        inv.slots.fill(Stack::new(5, 64));
        inv.slots[0].count = 61;
        w.set(&mut inv, 9, Stack::new(17, 1));
        w.click(&mut inv, 0, false, true);
        assert_eq!(inv.slots[0].count, 61);
        assert_eq!(w.slots[9].count, 1);
        inv.slots[1].count = 63;
        w.click(&mut inv, 0, false, true);
        assert!(w.slots[0].empty() && w.slots[9].empty());
        assert!(inv.slots.iter().all(|s| s.count == 64));
    }

    #[test]
    fn armor_and_hotbar_survive_protocol_roundtrip() {
        let mut w = Window::inventory();
        let mut inv = Inventory::default();
        inv.cursor = Stack::new(310, 1);
        inv.cursor.wear(19);
        w.click(&mut inv, 8, false, false);
        assert!(inv.armor[3].empty());
        w.click(&mut inv, 5, false, false);
        assert_eq!(inv.armor[0].damage, 19);
        assert!(inv.cursor.empty());
        w.set(&mut inv, 36, Stack::new(4, 17));
        w.set(&mut inv, 9, Stack::new(13, 9));
        let items = w.items(&inv);
        assert_eq!(items[5], inv.armor[0]);
        assert_eq!(items[36], inv.slots[0]);
        assert_eq!(items[9], inv.slots[9]);
        w.click(&mut inv, 9, true, false);
        assert_eq!(inv.cursor.count, 5);
        assert_eq!(w.click(&mut inv, -999, true, false), [Stack::new(13, 1)]);
        assert_eq!(inv.cursor.count, 4);
        assert_eq!(inv.slots[9].count, 4);
    }
}
