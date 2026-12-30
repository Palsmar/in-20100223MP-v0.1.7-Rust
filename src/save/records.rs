use super::invalid;
use super::nbt::{Compound, Output};
use crate::{item, Container, Entity, Inventory, Player, Stack, World};
use glam::{IVec3, Vec3};
use std::collections::HashMap;
use std::io;

fn write_stack(out: &mut Output, stack: Stack) -> io::Result<()> {
    out.short("id", stack.id.into())?;
    out.byte("Count", stack.count)?;
    out.short("Damage", stack.damage.into())?;
    out.end()
}

fn read_stack(tag: &Compound) -> Stack {
    let stack = Stack {
        id: tag.int("id", 0) as u16,
        count: tag.int("Count", 0) as u8,
        damage: tag.int("Damage", 0) as u16,
    };
    if stack.empty() {
        Stack::default()
    } else {
        stack
    }
}

fn write_slots(out: &mut Output, key: &str, slots: &[Stack], armor: &[Stack]) -> io::Result<()> {
    // Java indexes boots first (100) and the helmet last (103).
    let all = slots
        .iter()
        .enumerate()
        .chain((100..).zip(armor.iter().rev()))
        .filter(|(_, s)| !s.empty());
    out.records(key, all.clone().count())?;
    for (i, &stack) in all {
        out.byte("Slot", i as u8)?;
        write_stack(out, stack)?;
    }
    Ok(())
}

fn read_slots(tag: &Compound, key: &str, slots: &mut [Stack], armor: &mut [Stack]) {
    for entry in tag.records(key) {
        let slot = entry.int("Slot", -1);
        let target = match slot {
            100..=103 => armor.get_mut((103 - slot) as usize),
            _ => slots.get_mut(slot as usize),
        };
        if let Some(target) = target {
            *target = read_stack(entry);
        }
    }
}

pub(super) fn write_container(out: &mut Output, p: IVec3, c: &Container) -> io::Result<()> {
    out.int("Pos", p.x | p.y << 10 | p.z << 20)?;
    match c.slots.len() {
        27 => out.text("id", "Chest")?,
        3 => {
            out.text("id", "Furnace")?;
            out.short("BurnTime", c.burn)?;
            out.short("CookTime", c.cook)?;
            out.short("FuelTime", c.fuel)?;
        }
        _ => return Err(invalid("invalid tile inventory size")),
    }
    write_slots(out, "Items", &c.slots, &[])?;
    out.end()
}

pub(super) fn read_container(tag: &Compound) -> Option<(IVec3, Container)> {
    let packed = tag.int("Pos", -1);
    if !(0..1 << 30).contains(&packed) {
        return None;
    }
    let p = IVec3::new(packed & 1023, (packed >> 10) & 1023, packed >> 20);
    let mut c = match tag.text("id")? {
        "Furnace" => Container::furnace(),
        "Chest" => Container::chest(),
        _ => return None,
    };
    read_slots(tag, "Items", &mut c.slots, &mut []);
    if c.slots.len() == 3 {
        c.burn = tag.int("BurnTime", 0);
        c.cook = tag.int("CookTime", 0);
        c.fuel = tag.int("FuelTime", item::burn_time(c.slots[1].id));
    }
    Some((p, c))
}

struct Body {
    pos: Vec3,
    motion: Vec3,
    yaw: f32,
    pitch: f32,
    fall: f32,
    fire: i32,
    air: i32,
    grounded: bool,
}

impl Body {
    fn validate(&self) -> io::Result<()> {
        if !self.pos.is_finite()
            || !self.motion.is_finite()
            || !self.yaw.is_finite()
            || !self.pitch.is_finite()
            || !self.fall.is_finite()
            || self.pos.abs().max_element() > 1_000_000.0
            || self.motion.abs().max_element() > 128.0
        {
            return Err(invalid("invalid entity position or movement"));
        }
        Ok(())
    }

    fn write(&self, out: &mut Output, name: &str) -> io::Result<()> {
        self.validate()?;
        out.text("id", name)?;
        out.floats("Pos", &self.pos.to_array())?;
        out.floats("Motion", &self.motion.to_array())?;
        out.floats("Rotation", &[self.yaw, self.pitch])?;
        out.float("FallDistance", self.fall)?;
        out.short("Fire", self.fire)?;
        out.short("Air", self.air)?;
        out.byte("OnGround", self.grounded as u8)
    }

    fn read(tag: &Compound) -> io::Result<Self> {
        let [yaw, pitch] = tag.floats("Rotation")?;
        let body = Self {
            pos: Vec3::from_array(tag.floats("Pos")?),
            motion: Vec3::from_array(tag.floats("Motion")?),
            yaw,
            pitch,
            fall: tag.float("FallDistance"),
            fire: tag.int("Fire", 0),
            air: tag.int("Air", 300),
            grounded: tag.bool("OnGround", false),
        };
        body.validate()?;
        Ok(body)
    }
}

fn write_living(
    out: &mut Output,
    health: i16,
    hurt: i32,
    death: i32,
    attack: i32,
) -> io::Result<()> {
    out.short("Health", health.into())?;
    out.short("HurtTime", hurt)?;
    out.short("DeathTime", death)?;
    out.short("AttackTime", attack)
}

// The original player Entity.y is the standing eye position, not the feet.
const PLAYER_OFFSET: Vec3 = Vec3::new(0.0, 1.62, 0.0);

pub(super) fn write_player(out: &mut Output, p: &Player, name: &str) -> io::Result<()> {
    Body {
        pos: p.pos + PLAYER_OFFSET,
        motion: p.vel,
        yaw: p.yaw,
        pitch: p.pitch,
        fall: p.fall_distance,
        fire: p.fire,
        air: p.air,
        grounded: p.on_ground,
    }
    .write(out, name)?;
    write_living(out, p.health, p.hurt_time, 0, 0)?;
    out.int("Score", p.score)?;
    out.text("Username", &p.name)?;
    out.byte("SelectedItemSlot", p.inv.selected as u8)?;
    write_slots(out, "Inventory", &p.inv.slots, &p.inv.armor)?;
    if !p.inv.cursor.empty() {
        out.compound("Cursor")?;
        write_stack(out, p.inv.cursor)?;
    }
    out.end()
}

pub(super) fn restore_player(tag: &Compound, p: &mut Player) -> io::Result<()> {
    let body = Body::read(tag)?;
    let mut inv = Inventory::default();
    read_slots(tag, "Inventory", &mut inv.slots, &mut inv.armor);
    if let Some(cursor) = tag.compound("Cursor") {
        inv.cursor = read_stack(cursor);
    }
    let selected = tag.int("SelectedItemSlot", 0);
    if (0..9).contains(&selected) {
        inv.selected = selected as usize;
    }
    p.pos = body.pos - PLAYER_OFFSET;
    p.prev_pos = p.pos;
    p.vel = body.motion;
    p.yaw = body.yaw;
    p.pitch = body.pitch;
    p.fall_distance = body.fall;
    p.fire = body.fire;
    p.air = body.air;
    p.on_ground = body.grounded;
    p.health = tag.int("Health", 10) as i16;
    p.hurt_time = tag.int("HurtTime", 0);
    p.score = tag.int("Score", 0);
    p.inv = inv;
    p.window = None;
    Ok(())
}

const KINDS: &[(u8, &str)] = &[
    (1, "Item"),
    (9, "Painting"),
    (10, "Arrow"),
    (20, "PrimedTnt"),
    (48, "Mob"),
    (49, "Monster"),
    (50, "Creeper"),
    (51, "Skeleton"),
    (52, "Spider"),
    (53, "Giant"),
    (54, "Zombie"),
    (90, "Pig"),
    (91, "Sheep"),
];

pub(super) fn write_entity(out: &mut Output, e: &Entity) -> io::Result<()> {
    let &(_, name) = KINDS
        .iter()
        .find(|&&(id, _)| id == e.kind)
        .ok_or_else(|| invalid("unknown entity kind"))?;
    Body {
        pos: if e.kind == 9 { e.center() } else { e.pos },
        motion: e.vel,
        yaw: e.yaw,
        pitch: e.pitch,
        fall: e.fall_distance,
        fire: e.fire,
        air: e.air,
        grounded: e.on_ground,
    }
    .write(out, name)?;
    out.int("EntityID", e.id)?;
    out.int("Owner", e.owner)?;
    if e.kind == 1 {
        out.short("Age", e.age)?;
        out.short("Health", e.health.into())?;
    } else {
        out.int("Age", e.age)?;
    }
    if !e.stack.empty() {
        out.compound("Item")?;
        write_stack(out, e.stack)?;
    }
    if e.armor.iter().any(|s| !s.empty()) {
        write_slots(out, "Inventory", &[], &e.armor)?;
    }
    match e.kind {
        9 => {
            out.byte("Dir", e.direction as u8)?;
            out.text("Motive", &e.name)?;
            out.int("TileX", e.pos.x as i32)?;
            out.int("TileY", e.pos.y as i32)?;
            out.int("TileZ", e.pos.z as i32)?;
        }
        10 => {
            out.short("xTile", e.stuck.x)?;
            out.short("yTile", e.stuck.y)?;
            out.short("zTile", e.stuck.z)?;
            out.byte("inTile", e.in_tile)?;
            out.byte("shake", e.shake as u8)?;
            out.byte("inGround", e.on_ground as u8)?;
        }
        20 => out.byte("Fuse", e.fuse as u8)?,
        48..=54 | 90 | 91 => {
            write_living(out, e.health, e.hurt_time, e.death_time, e.attack_time)?;
            if e.kind == 91 {
                out.byte("Sheared", e.sheared as u8)?;
            }
            if e.kind == 50 {
                out.int("Fuse", e.fuse)?;
            }
        }
        _ => {}
    }
    out.end()
}

pub(super) fn read_entity(tag: &Compound) -> io::Result<Option<Entity>> {
    let Some(&(kind, _)) = KINDS
        .iter()
        .find(|&&(_, name)| tag.text("id") == Some(name))
    else {
        return Ok(None);
    };
    let body = Body::read(tag)?;
    let mut e = Entity::new(kind, body.pos);
    e.vel = body.motion;
    e.yaw = body.yaw;
    e.pitch = body.pitch;
    e.fall_distance = body.fall;
    e.fire = body.fire;
    e.air = body.air;
    e.on_ground = body.grounded;
    e.id = tag.int("EntityID", 0);
    e.owner = tag.int("Owner", e.owner);
    e.age = tag.int("Age", e.age);
    if let Some(stack) = tag.compound("Item") {
        e.stack = read_stack(stack);
    }
    read_slots(tag, "Inventory", &mut [], &mut e.armor);
    match kind {
        1 => {
            if e.stack.empty() {
                return Ok(None);
            }
            e.health = (tag.int("Health", e.health.into()) & 255) as i16;
        }
        9 => {
            e.name = tag.text("Motive").unwrap_or("Kebab").to_owned();
            e.direction = tag.int("Dir", 0) & 3;
            e.yaw = (e.direction * 90) as f32;
            e.pos = IVec3::new(
                tag.int("TileX", 0),
                tag.int("TileY", 0),
                tag.int("TileZ", 0),
            )
            .as_vec3();
            e.prev_pos = e.pos;
        }
        10 => {
            e.stuck = IVec3::new(
                tag.int("xTile", -1),
                tag.int("yTile", -1),
                tag.int("zTile", -1),
            );
            e.in_tile = tag.int("inTile", 0) as u8;
            e.shake = tag.int("shake", 0);
            e.on_ground = tag.bool("inGround", e.on_ground);
        }
        20 => e.fuse = tag.int("Fuse", e.fuse),
        48..=54 | 90 | 91 => {
            e.health = tag.int("Health", 10) as i16;
            e.hurt_time = tag.int("HurtTime", 0);
            e.death_time = tag.int("DeathTime", 0);
            e.attack_time = tag.int("AttackTime", 0);
            e.sheared = tag.bool("Sheared", false);
            e.fuse = tag.int("Fuse", e.fuse);
        }
        _ => {}
    }
    Ok(Some(e))
}

pub(super) fn spawn_entities(world: &mut World, entities: Vec<Entity>) {
    // Runtime IDs are reassigned on spawn. Preserve projectile attribution
    // across gaps left by entities removed before the save.
    let mut ids = HashMap::new();
    let has_owners = entities.iter().any(|e| e.owner > 0);
    world.entities.reserve(entities.len());
    for mut e in entities {
        let old = std::mem::take(&mut e.id);
        let id = world.spawn_entity(e);
        if has_owners && old > 0 {
            ids.insert(old, id);
        }
    }
    if !ids.is_empty() {
        for e in &mut world.entities {
            if let Some(&id) = ids.get(&e.owner) {
                e.owner = id;
            }
        }
    }
}
