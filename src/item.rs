mod crafting;
mod window;

pub use window::{Container, Window};

// The first nine entries are also the initial creative hotbar. ContainerCreative
// appends registered items with shiftedIndex > 256, not >= 256.
pub const CREATIVE: &[u16] = &[
    1, 4, 45, 3, 5, 17, 18, 50, 44, 20, 48, 6, 37, 38, 39, 40, 12, 13, 19, 21, 22, 23, 24, 25, 26,
    27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 16, 15, 14, 56, 42, 41, 57, 47, 46, 49, 54, 58, 61,
    257, 258, 259, 260, 261, 262, 263, 264, 265, 266, 267, 268, 269, 270, 271, 272, 273, 274, 275,
    276, 277, 278, 279, 280, 281, 282, 283, 284, 285, 286, 287, 288, 289, 290, 291, 292, 293, 294,
    295, 296, 297, 298, 299, 300, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311, 312, 313,
    314, 315, 316, 317, 318, 319, 320, 321,
];

// Tile ID -> display name, terrain atlas tile, hardness.
const TILES: [(&str, u8, f32); 63] = [
    ("Air", 0, 0.0),
    ("Stone", 1, 1.5),
    ("Grass", 3, 0.6),
    ("Dirt", 2, 0.5),
    ("Cobblestone", 16, 2.0),
    ("Wooden Planks", 4, 2.0),
    ("Sapling", 15, 0.0),
    ("Bedrock", 17, -1.0),
    ("Flowing Water", 14, 100.0),
    ("Water", 14, 100.0),
    ("Flowing Lava", 30, 0.0),
    ("Lava", 30, 100.0),
    ("Sand", 18, 0.5),
    ("Gravel", 19, 0.6),
    ("Gold Ore", 32, 3.0),
    ("Iron Ore", 33, 3.0),
    ("Coal Ore", 34, 3.0),
    ("Wood", 20, 2.0),
    ("Leaves", 52, 0.2),
    ("Sponge", 48, 0.6),
    ("Glass", 49, 0.3),
    ("Red Cloth", 64, 0.8),
    ("Orange Cloth", 65, 0.8),
    ("Yellow Cloth", 66, 0.8),
    ("Chartreuse Cloth", 67, 0.8),
    ("Green Cloth", 68, 0.8),
    ("Spring Green Cloth", 69, 0.8),
    ("Cyan Cloth", 70, 0.8),
    ("Capri Cloth", 71, 0.8),
    ("Ultramarine Cloth", 72, 0.8),
    ("Violet Cloth", 73, 0.8),
    ("Purple Cloth", 74, 0.8),
    ("Magenta Cloth", 75, 0.8),
    ("Rose Cloth", 76, 0.8),
    ("Dark Gray Cloth", 77, 0.8),
    ("Gray Cloth", 78, 0.8),
    ("White Cloth", 79, 0.8),
    ("Dandelion", 13, 0.0),
    ("Rose", 12, 0.0),
    ("Brown Mushroom", 29, 0.0),
    ("Red Mushroom", 28, 0.0),
    ("Block of Gold", 39, 3.0),
    ("Block of Iron", 38, 5.0),
    ("Double Stone Slab", 6, 2.0),
    ("Stone Slab", 6, 2.0),
    ("Bricks", 7, 2.0),
    ("TNT", 8, 0.0),
    ("Bookshelf", 35, 1.5),
    ("Mossy Cobblestone", 36, 2.0),
    ("Obsidian", 37, 10.0),
    ("Torch", 80, 0.0),
    ("Fire", 31, 0.0),
    ("Water Source", 14, 0.0),
    ("Lava Source", 30, 0.0),
    ("Chest", 26, 2.5),
    ("Gear", 62, 0.5),
    ("Diamond Ore", 50, 3.0),
    ("Block of Diamond", 40, 5.0),
    ("Workbench", 59, 2.5),
    ("Crops", 88, 0.0),
    ("Farmland", 87, 0.6),
    ("Furnace", 45, 3.5),
    ("Burning Furnace", 45, 3.5),
];

// Item.shiftedIndex - 256 -> display name and items atlas tile.
const ITEMS: [(&str, u8); 66] = [
    ("Iron Shovel", 82),
    ("Iron Pickaxe", 98),
    ("Iron Axe", 114),
    ("Flint and Steel", 5),
    ("Apple", 10),
    ("Bow", 21),
    ("Arrow", 37),
    ("Coal", 7),
    ("Diamond", 55),
    ("Iron Ingot", 23),
    ("Gold Ingot", 39),
    ("Iron Sword", 66),
    ("Wooden Sword", 64),
    ("Wooden Shovel", 80),
    ("Wooden Pickaxe", 96),
    ("Wooden Axe", 112),
    ("Stone Sword", 65),
    ("Stone Shovel", 81),
    ("Stone Pickaxe", 97),
    ("Stone Axe", 113),
    ("Diamond Sword", 67),
    ("Diamond Shovel", 83),
    ("Diamond Pickaxe", 99),
    ("Diamond Axe", 115),
    ("Stick", 53),
    ("Bowl", 71),
    ("Mushroom Stew", 72),
    ("Golden Sword", 68),
    ("Golden Shovel", 84),
    ("Golden Pickaxe", 100),
    ("Golden Axe", 116),
    ("String", 8),
    ("Feather", 24),
    ("Gunpowder", 40),
    ("Wooden Hoe", 128),
    ("Stone Hoe", 129),
    ("Iron Hoe", 130),
    ("Diamond Hoe", 131),
    ("Golden Hoe", 132),
    ("Seeds", 9),
    ("Wheat", 25),
    ("Bread", 41),
    ("Leather Helmet", 0),
    ("Leather Chestplate", 16),
    ("Leather Leggings", 32),
    ("Leather Boots", 48),
    ("Chain Helmet", 1),
    ("Chain Chestplate", 17),
    ("Chain Leggings", 33),
    ("Chain Boots", 49),
    ("Iron Helmet", 2),
    ("Iron Chestplate", 18),
    ("Iron Leggings", 34),
    ("Iron Boots", 50),
    ("Diamond Helmet", 3),
    ("Diamond Chestplate", 19),
    ("Diamond Leggings", 35),
    ("Diamond Boots", 51),
    ("Golden Helmet", 4),
    ("Golden Chestplate", 20),
    ("Golden Leggings", 36),
    ("Golden Boots", 52),
    ("Flint", 6),
    ("Raw Porkchop", 87),
    ("Cooked Porkchop", 88),
    ("Painting", 26),
];

pub fn name(id: u16) -> &'static str {
    match id {
        0..=62 => TILES[id as usize].0,
        256..=321 => ITEMS[id as usize - 256].0,
        _ => "Unknown",
    }
}

pub fn icon(id: u16) -> u8 {
    match id {
        0..=62 => texture(id as u8, 2, 0),
        256..=321 => ITEMS[id as usize - 256].1,
        _ => 0,
    }
}

pub fn texture(id: u8, face: u8, meta: u8) -> u8 {
    let Some(&(_, base, _)) = TILES.get(id as usize) else {
        return 0;
    };
    match (id, face) {
        (2, 0) => 2,
        (2, 1) => 0,
        (8 | 9, 2..=5) => 46,
        (17, 0 | 1) => 21,
        (41 | 42 | 57, 0) => base + 16,
        (41 | 42 | 57, 1) => base - 16,
        (43 | 44, 2..=5) => 5,
        (46, 0) => 10,
        (46, 1) => 9,
        (47, 0 | 1) => 4,
        (54, 0 | 1) => 25,
        (54, 3) => 27,
        (58, 0) => 4,
        (58, 1) => 43,
        (58, 2 | 4) => 60,
        (59, _) => 88 + meta.min(7),
        (60, 1) => {
            if meta > 0 {
                86
            } else {
                87
            }
        }
        (60, _) => 2,
        (61 | 62, 0 | 1) => 1,
        (61 | 62, _) if face == if meta == 0 { 3 } else { meta } => {
            if id == 62 {
                61
            } else {
                44
            }
        }
        _ => base,
    }
}

pub fn solid(id: u8) -> bool {
    matches!(id, 1..=5 | 7 | 12..=36 | 41..=49 | 52..=54 | 56..=58 | 60..=62)
}

pub fn opaque(id: u8) -> bool {
    solid(id) && !matches!(id, 18 | 20 | 44 | 60)
}

pub fn emission(id: u8) -> u8 {
    match id {
        10 | 11 | 51 => 15,
        50 | 62 => 13,
        39 => 1,
        _ => 0,
    }
}

pub fn hardness(id: u8) -> f32 {
    TILES.get(id as usize).map_or(0.0, |t| t.2)
}

pub fn resistance(id: u8) -> f32 {
    // setResistance(r) overrides the usual hardness * 5, and the explosion
    // uses the stored value divided by five. Flowing lava sets it first.
    match id {
        1 | 4 | 41..=45 | 48 | 49 | 57 => 6.0,
        5 | 14..=16 | 56 => 3.0,
        7 => 3_600_000.0,
        10 => 1.2,
        _ => hardness(id),
    }
}

pub fn sound(id: u8) -> &'static str {
    match id {
        2 | 6 | 18 | 19 | 37..=40 | 46 | 59 => "step.grass",
        3 | 13 | 60 => "step.gravel",
        5 | 17 | 47 | 50..=54 | 58 => "step.wood",
        12 => "step.sand",
        21..=36 => "step.cloth",
        _ => "step.stone",
    }
}

pub fn break_sound(id: u8) -> &'static str {
    match id {
        12 => "step.gravel",
        20 => "random.glass",
        _ => sound(id),
    }
}

pub fn sound_pitch(id: u8) -> f32 {
    if matches!(id, 41 | 42 | 55 | 57) {
        1.5
    } else {
        1.0
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Sword,
    Shovel,
    Pickaxe,
    Axe,
    Hoe,
    Other,
}

// Gold digging tools and swords use the wooden tier, but the gold hoe has
// its own tier. The iron sword is not contiguous with the other iron tools.
fn tool(id: u16) -> (Tool, u16) {
    use Tool::*;
    match id {
        256..=258 => ([Shovel, Pickaxe, Axe][id as usize - 256], 2),
        267 => (Sword, 2),
        268..=279 | 283..=286 => {
            let (index, tier) = match id {
                268..=271 => (id - 268, 0),
                272..=275 => (id - 272, 1),
                276..=279 => (id - 276, 3),
                _ => (id - 283, 0),
            };
            ([Sword, Shovel, Pickaxe, Axe][index as usize], tier)
        }
        290..=294 => (Hoe, id - 290),
        _ => (Other, 0),
    }
}

pub fn harvest(id: u8, held: u16) -> bool {
    let (kind, tier) = tool(held);
    match id {
        49 => kind == Tool::Pickaxe && tier == 3,
        14 | 41 | 56 | 57 => kind == Tool::Pickaxe && tier >= 2,
        15 | 42 => kind == Tool::Pickaxe && tier > 0,
        1 | 4 | 7 | 16 | 43..=45 | 48 | 61 | 62 => kind == Tool::Pickaxe,
        _ => true,
    }
}

pub fn strength(id: u8, held: u16) -> f32 {
    let h = hardness(id);
    if h < 0.0 || id == 0 {
        return 0.0;
    }
    if h == 0.0 {
        return 1.0;
    }
    if !harvest(id, held) {
        return 1.0 / h / 100.0;
    }
    let (kind, tier) = tool(held);
    let effective = match kind {
        Tool::Shovel => matches!(id, 2 | 3 | 12 | 13),
        Tool::Pickaxe => matches!(id, 1 | 4 | 14..=16 | 41..=44 | 48 | 56 | 57),
        Tool::Axe => matches!(id, 5 | 17 | 47 | 54),
        Tool::Sword => return 1.5 / h / 30.0,
        _ => false,
    };
    let speed = if effective {
        (tier + 1) as f32 * 2.0
    } else {
        1.0
    };
    speed / h / 30.0
}

pub fn drops(id: u8, meta: u8, mut random: u32) -> Vec<Stack> {
    let item = match id {
        0 | 7..=11 | 20 | 46 | 47 | 51 | 63.. => return Vec::new(),
        // Both obsidian and stone are instances of StoneTile in this version.
        1 | 49 => 4,
        2 | 60 => 3,
        13 if random % 10 == 0 => 318,
        16 => 263,
        18 if random % 10 == 0 => 6,
        18 => return Vec::new(),
        43 => 44,
        56 => 264,
        59 => {
            let mut out = Vec::new();
            // Three independent nextInt(15) seed trials from one random word.
            for _ in 0..3 {
                if random % 15 <= meta as u32 {
                    out.push(Stack::new(295, 1));
                }
                random /= 15;
            }
            if meta == 7 {
                out.push(Stack::new(296, 1));
            }
            return out;
        }
        _ => id as u16,
    };
    vec![Stack::new(item, 1)]
}

pub fn damage(held: u16) -> i16 {
    let (kind, tier) = tool(held);
    let tier = tier as i16;
    match kind {
        Tool::Sword => 4 + tier * 2,
        Tool::Shovel => 1 + tier,
        Tool::Pickaxe => 2 + tier,
        Tool::Axe => 3 + tier,
        _ => 1,
    }
}

pub fn mining_wear(held: u16) -> u16 {
    match tool(held).0 {
        Tool::Sword => 2,
        Tool::Shovel | Tool::Pickaxe | Tool::Axe => 1,
        _ => 0,
    }
}

pub fn attack_wear(held: u16) -> u16 {
    match tool(held).0 {
        Tool::Sword => 1,
        Tool::Shovel | Tool::Pickaxe | Tool::Axe => 2,
        _ => 0,
    }
}

pub fn durability(id: u16) -> u16 {
    match id {
        259 => 64,
        298..=317 => {
            let index = (id - 298) as usize;
            let level = [0, 1, 2, 3, 1][index / 4];
            ([11u16, 16, 15, 13][index % 4] * 3) << level
        }
        _ => match tool(id) {
            (Tool::Other, _) => 0,
            (_, tier) => 32 << tier,
        },
    }
}

pub fn food(id: u16) -> i16 {
    match id {
        260 => 4,
        282 => 10,
        297 => 5,
        319 => 3,
        320 => 8,
        _ => 0,
    }
}

pub fn max_stack(id: u16) -> u8 {
    match id {
        256..=261 | 267..=279 | 282..=286 | 290..=294 | 297..=317 | 319 | 320 => 1,
        _ => 64,
    }
}

pub fn burn_time(id: u16) -> i32 {
    match id {
        5 | 17 | 47 | 54 | 58 => 300,
        280 => 100,
        263 => 1600,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stack {
    pub id: u16,
    pub count: u8,
    pub damage: u16,
}

impl Stack {
    pub fn new(id: u16, count: u8) -> Self {
        if id == 0 || count == 0 {
            return Self::default();
        }
        Self {
            id,
            count,
            damage: 0,
        }
    }

    pub fn empty(&self) -> bool {
        self.id == 0 || self.count == 0
    }

    pub fn take(&mut self, count: u8) -> Self {
        if count == 0 || self.empty() {
            return Self::default();
        }
        if count >= self.count {
            return std::mem::take(self);
        }
        self.count -= count;
        Self { count, ..*self }
    }

    pub fn wear(&mut self, amount: u16) {
        if amount == 0 || self.empty() {
            return;
        }
        let limit = durability(self.id);
        if limit == 0 {
            return;
        }
        self.damage = self.damage.saturating_add(amount);
        if self.damage > limit {
            self.take(1);
            self.damage = 0;
        }
    }

    fn compatible(&self, other: Self) -> bool {
        self.id == other.id && self.damage == other.damage
    }

    fn room(&self, incoming: Self) -> u8 {
        if self.empty() {
            max_stack(incoming.id)
        } else if self.compatible(incoming) {
            max_stack(self.id).saturating_sub(self.count)
        } else {
            0
        }
    }

    // Merge existing stacks first, then fill empty slots in the same order.
    fn insert(&mut self, slots: &mut [Stack], order: impl Iterator<Item = usize> + Clone) {
        if self.empty() {
            return;
        }
        if max_stack(self.id) > 1 {
            for i in order.clone() {
                let slot = &mut slots[i];
                if !slot.empty() && slot.compatible(*self) {
                    slot.count += self.take(slot.room(*self)).count;
                    if self.empty() {
                        return;
                    }
                }
            }
        }
        for i in order {
            if slots[i].empty() {
                slots[i] = self.take(max_stack(self.id));
                if self.empty() {
                    return;
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Inventory {
    pub slots: [Stack; 36],
    pub armor: [Stack; 4],
    pub selected: usize,
    pub cursor: Stack,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            slots: [Stack::default(); 36],
            armor: [Stack::default(); 4],
            selected: 0,
            cursor: Stack::default(),
        }
    }
}

impl Inventory {
    pub fn new(survival: bool) -> Self {
        let mut inventory = Self::default();
        if !survival {
            for (slot, &id) in inventory.slots[..9].iter_mut().zip(CREATIVE) {
                *slot = Stack::new(id, 1);
            }
        }
        inventory
    }

    pub fn add(&mut self, mut stack: Stack) -> Stack {
        stack.insert(&mut self.slots, 0..36);
        stack
    }

    pub fn consume(&mut self, id: u16) -> bool {
        if let Some(slot) = self.slots.iter_mut().find(|s| !s.empty() && s.id == id) {
            slot.take(1);
            true
        } else {
            false
        }
    }

    pub fn armor_value(&self) -> i32 {
        let (mut value, mut remaining, mut total) = (0, 0, 0);
        for s in &self.armor {
            if !s.empty() && (298..=317).contains(&s.id) {
                let max = durability(s.id);
                value += [3, 8, 6, 3][(s.id as usize - 298) % 4];
                remaining += max.saturating_sub(s.damage) as i32;
                total += max as i32;
            }
        }
        if total == 0 {
            0
        } else {
            (value - 1) * remaining / total + 1
        }
    }

    pub fn damage_armor(&mut self, amount: u16) {
        for s in &mut self.armor {
            if (298..=317).contains(&s.id) {
                s.wear(amount);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harvesting_and_efficiency_are_distinct() {
        assert!(!harvest(56, 274));
        assert!(harvest(56, 257));
        assert!(harvest(49, 278));
        assert!(!harvest(49, 257));
        assert_eq!(strength(49, 278), 1.0 / 10.0 / 30.0);
        assert_eq!(strength(1, 278), 8.0 / 1.5 / 30.0);
        assert_eq!(strength(1, 285), strength(1, 270));
        assert_eq!(strength(7, 278), 0.0);
    }

    #[test]
    fn armor_still_protects_at_last_point() {
        let mut inv = Inventory::default();
        inv.armor[0] = Stack::new(298, 1);
        assert_eq!(inv.armor_value(), 3);
        inv.damage_armor(33);
        assert_eq!(inv.armor_value(), 1);
        inv.damage_armor(1);
        assert_eq!(inv.armor[0], Stack::default());
        assert_eq!(inv.armor_value(), 0);
    }

    #[test]
    fn pickup_merges_before_using_empty_slots() {
        let mut inv = Inventory::default();
        inv.slots[34] = Stack::new(4, 63);
        assert!(inv.add(Stack::new(4, 3)).empty());
        assert_eq!(inv.slots[0], Stack::new(4, 2));
        inv.slots.fill(Stack::new(4, 64));
        inv.slots[2].count = 63;
        assert_eq!(inv.add(Stack::new(4, 3)), Stack::new(4, 2));
    }
}
