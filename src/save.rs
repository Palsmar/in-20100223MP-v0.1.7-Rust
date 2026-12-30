//! Gzipped Indev MinecraftLevel and standalone server player files.
mod nbt;
mod records;

use crate::{Entity, Player, World};
use flate2::{bufread::GzDecoder, write::GzEncoder, Compression};
use glam::IVec3;
use nbt::{Compound, Input, Output};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

// Ten bits per axis in TileEntity.Pos. Accept all generator shapes, including
// 256 x 64 x 1024, plus larger custom maps up to 64 Mi voxels.
const MAX_VOXELS: usize = 64 * 1024 * 1024;
const MAX_RECORDS: usize = 65_536;
const LEVEL_LIMIT: usize = 3 * MAX_VOXELS + 32 * 1024 * 1024;
const PLAYER_LIMIT: usize = 1024 * 1024;
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

/// Maximum compressed size for a .mclevel file, checked before reading an upload.
pub const MAX_LEVEL_BYTES: usize = compressed_limit(LEVEL_LIMIT);

const fn compressed_limit(limit: usize) -> usize {
    limit + limit / 16
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_gzip<T>(
    source: impl BufRead,
    size: u64,
    limit: usize,
    read: impl FnOnce(&mut Input) -> io::Result<T>,
) -> io::Result<T> {
    if size > compressed_limit(limit) as u64 {
        return Err(invalid("compressed save is too large"));
    }
    let decoder = GzDecoder::new(source);
    let mut reader = BufReader::new(decoder.take(limit as u64 + 1));
    let value = read(&mut Input::root(&mut reader, limit)?)?;
    // Force validation of the gzip trailer, even when NBT ends on a buffer
    // boundary. A byte beyond the limit is never mistaken for a clean EOF.
    if !reader.fill_buf()?.is_empty()
        || reader.get_ref().limit() == 0
        || !reader
            .into_inner()
            .into_inner()
            .into_inner()
            .fill_buf()?
            .is_empty()
    {
        return Err(invalid("oversized or trailing data in save"));
    }
    Ok(value)
}

fn encode_gzip<W: io::Write>(
    sink: W,
    limit: usize,
    encode: impl FnOnce(&mut Output) -> io::Result<()>,
) -> io::Result<W> {
    let mut writer = BufWriter::new(GzEncoder::new(sink, Compression::fast()));
    encode(&mut Output::new(&mut writer, limit))?;
    writer.into_inner().map_err(|e| e.into_error())?.finish()
}

fn write_gzip(
    path: &Path,
    limit: usize,
    encode: impl FnOnce(&mut Output) -> io::Result<()>,
) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    // Adjacent, exclusively-created files also isolate simultaneous autosaves.
    let (temp, file) = loop {
        let seq = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!(".indev-{}-{seq}.tmp", std::process::id()));
        match OpenOptions::new().create_new(true).write(true).open(&temp) {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = (|| {
        encode_gzip(file, limit, encode)?.sync_all()?;
        fs::rename(&temp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(temp);
        return Err(e);
    }
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

pub fn save_player(path: &Path, player: &Player) -> io::Result<()> {
    write_gzip(path, PLAYER_LIMIT, |out| {
        out.compound("")?;
        records::write_player(out, player, "ServerPlayer")
    })
}

pub fn load_player(path: &Path, player: &mut Player) -> io::Result<()> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let tag = read_gzip(BufReader::new(file), size, PLAYER_LIMIT, |input| {
        input.record()
    })?;
    if !matches!(
        tag.text("id"),
        Some("ServerPlayer" | "LocalPlayer" | "Player")
    ) {
        return Err(invalid("not an Indev player file"));
    }
    // The connection's name, entity ID and game mode remain authoritative.
    records::restore_player(&tag, player)
}

fn volume(width: i32, height: i32, depth: i32) -> io::Result<usize> {
    if ![width, height, depth]
        .iter()
        .all(|n| (1..=1024).contains(n))
    {
        return Err(invalid("invalid map dimensions"));
    }
    let size = (width * height * depth) as usize;
    if size > MAX_VOXELS {
        return Err(invalid("map is too large"));
    }
    Ok(size)
}

fn write_map(out: &mut Output, w: &World) -> io::Result<()> {
    let size = volume(w.width, w.height, w.depth)?;
    if [w.blocks.len(), w.data.len(), w.light.len()] != [size; 3] {
        return Err(invalid("world array length mismatch"));
    }
    out.compound("Map")?;
    out.short("Width", w.width)?;
    out.short("Height", w.height)?;
    out.short("Length", w.depth)?;
    let y = w
        .spawn
        .y
        .checked_add(1)
        .ok_or_else(|| invalid("invalid spawn height"))?;
    out.ints("Spawn", &[w.spawn.x, y, w.spawn.z])?;
    out.array("Blocks", &w.blocks)?;
    out.array("Data", &w.data)?;
    // Java stores effective brightness, not the two light channels used by Rust.
    out.array_header("LightData", size)?;
    let mut buf = [0; 8192];
    let dim = 15 - w.sky_light() as u8;
    for first in (0..size).step_by(buf.len()) {
        let len = (size - first).min(buf.len());
        for (i, b) in buf[..len].iter_mut().enumerate() {
            let raw = w.light[first + i];
            *b = (raw >> 4).max((raw & 15).saturating_sub(dim));
        }
        out.raw(&buf[..len])?;
    }
    out.end()
}

fn read_map(mut map: Compound) -> io::Result<World> {
    let width = map.int("Width", 0);
    let height = map.int("Height", 0);
    let depth = map.int("Length", 0);
    let size = volume(width, height, depth)?;
    let [x, y, z] = map.spawn()?;
    // The Java house floor is two cells below ySpawn; Rust stores feet.
    let y = y
        .checked_sub(1)
        .ok_or_else(|| invalid("invalid spawn height"))?;
    let blocks = map
        .take_array("Blocks", size)?
        .ok_or_else(|| invalid("map lacks Blocks"))?;
    let data = map.take_array("Data", size)?;
    // Before LightData was added, Data held light, not block metadata.
    let has_light = map.take_array("LightData", size)?.is_some();
    let mut w = World::new(width, height, depth);
    w.spawn = IVec3::new(x, y, z);
    w.blocks = blocks;
    if let (true, Some(data)) = (has_light, data) {
        w.data = data;
    }
    Ok(w)
}

fn write_settings(out: &mut Output, w: &World) -> io::Result<()> {
    out.compound("About")?;
    out.text("Author", &w.author)?;
    out.text("Name", &w.name)?;
    out.long("CreatedOn", w.created)?;
    out.byte("Survival", w.survival as u8)?;
    out.end()?;
    out.compound("Environment")?;
    out.int("CloudColor", w.cloud_color as i32)?;
    out.int("SkyColor", w.sky_color as i32)?;
    out.int("FogColor", w.fog_color as i32)?;
    out.byte("SkyBrightness", w.sky_brightness as u8)?;
    out.short("CloudHeight", w.cloud_height)?;
    out.short("SurroundingGroundHeight", w.ground_level)?;
    out.short("SurroundingWaterHeight", w.water_level)?;
    out.byte("SurroundingGroundType", 2)?;
    out.byte("SurroundingWaterType", w.default_fluid)?;
    out.short("TimeOfDay", w.time)?;
    // Additional world rules are ignored by the Java loader.
    out.long("Ticks", w.ticks as i64)?;
    out.byte("Difficulty", w.difficulty)?;
    out.byte("DayCycle", w.day_cycle as u8)?;
    out.byte("Physics", w.physics as u8)?;
    out.byte("MobGriefing", w.mob_griefing as u8)?;
    out.byte("SpawnAnimals", w.spawn_animals as u8)?;
    out.byte("SpawnMobs", w.spawn_mobs as u8)?;
    out.end()
}

fn read_settings(w: &mut World, about: &Compound, env: &Compound) {
    if let Some(name) = about.text("Name") {
        w.name = name.to_owned();
    }
    if let Some(author) = about.text("Author") {
        w.author = author.to_owned();
    }
    w.created = about.long("CreatedOn", w.created);
    w.survival = about.bool("Survival", true);
    w.cloud_color = env.int("CloudColor", w.cloud_color as i32) as u32;
    w.sky_color = env.int("SkyColor", w.sky_color as i32) as u32;
    w.fog_color = env.int("FogColor", w.fog_color as i32) as u32;
    let b = env.int("SkyBrightness", w.sky_brightness) as i8 as i32;
    w.sky_brightness = if b > 16 { b * 15 / 100 } else { b.max(0) };
    w.cloud_height = env.int("CloudHeight", w.cloud_height);
    w.ground_level = env.int("SurroundingGroundHeight", w.ground_level);
    w.water_level = env.int("SurroundingWaterHeight", w.water_level);
    w.default_fluid = env.int("SurroundingWaterType", w.default_fluid as i32) as u8;
    w.time = env.int("TimeOfDay", w.time).rem_euclid(24000);
    w.ticks = env.long("Ticks", 0).max(0) as u64;
    w.difficulty = env.int("Difficulty", w.difficulty.into()).clamp(0, 3) as u8;
    w.day_cycle = env.bool("DayCycle", w.day_cycle);
    w.physics = env.bool("Physics", w.physics);
    w.mob_griefing = env.bool("MobGriefing", w.mob_griefing);
    w.spawn_animals = env.bool("SpawnAnimals", w.spawn_animals);
    w.spawn_mobs = env.bool("SpawnMobs", w.spawn_mobs);
}

fn write_level(out: &mut Output, world: &World, player: Option<&Player>) -> io::Result<()> {
    out.compound("MinecraftLevel")?;
    write_settings(out, world)?;
    write_map(out, world)?;
    let entities = world.entities.iter().filter(|e| e.kind != 0);
    out.records(
        "Entities",
        entities.clone().count() + usize::from(player.is_some()),
    )?;
    if let Some(p) = player {
        records::write_player(out, p, "LocalPlayer")?;
    }
    for e in entities {
        records::write_entity(out, e)?;
    }
    out.records("TileEntities", world.containers.len())?;
    for (&pos, container) in &world.containers {
        if !world.contains(pos) {
            return Err(invalid("tile entity outside the map"));
        }
        records::write_container(out, pos, container)?;
    }
    out.end()
}

pub fn save(path: &Path, world: &World, player: Option<&Player>) -> io::Result<()> {
    write_gzip(path, LEVEL_LIMIT, |out| write_level(out, world, player))
}

/// Encode the same compressed .mclevel stream used by filesystem saves.
pub fn encode(world: &World, player: Option<&Player>) -> io::Result<Vec<u8>> {
    encode_gzip(Vec::new(), LEVEL_LIMIT, |out| {
        write_level(out, world, player)
    })
}

pub fn load(path: &Path) -> io::Result<(World, Option<Player>)> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    load_level(BufReader::new(file), size)
}

pub fn decode(bytes: &[u8]) -> io::Result<(World, Option<Player>)> {
    load_level(bytes, bytes.len() as u64)
}

fn load_level(source: impl BufRead, size: u64) -> io::Result<(World, Option<Player>)> {
    let (mut w, player) = read_gzip(source, size, LEVEL_LIMIT, read_level)?;
    w.relight();
    Ok((w, player))
}

fn read_level(input: &mut Input) -> io::Result<(World, Option<Player>)> {
    // NBTTagCompound uses a HashMap: the entity lists may precede the map.
    let mut about = Compound::default();
    let mut environment = Compound::default();
    let mut map = None;
    let mut local = None;
    let mut entities = Vec::<Entity>::new();
    let mut containers = HashMap::new();
    let mut seen = [false; 5];
    while let Some((kind, key)) = input.field()? {
        let Some(index) = ["About", "Environment", "Map", "Entities", "TileEntities"]
            .iter()
            .position(|&s| s == key)
        else {
            input.discard(kind)?;
            continue;
        };
        if std::mem::replace(&mut seen[index], true) {
            return Err(invalid("duplicate root section"));
        }
        match key.as_str() {
            "About" => about = input.section(kind)?,
            "Environment" => environment = input.section(kind)?,
            "Map" => map = Some(input.section(kind)?),
            "Entities" => input.records(kind, |tag| {
                if tag.text("id") == Some("LocalPlayer") {
                    local = Some(tag);
                } else if let Some(entity) = records::read_entity(&tag)? {
                    entities.push(entity);
                }
                Ok(())
            })?,
            "TileEntities" => input.records(kind, |tag| {
                if let Some((pos, container)) = records::read_container(&tag) {
                    containers.insert(pos, container);
                }
                Ok(())
            })?,
            _ => unreachable!(),
        }
    }
    let mut w = read_map(map.ok_or_else(|| invalid("missing Map section"))?)?;
    read_settings(&mut w, &about, &environment);
    containers.retain(|&pos, _| w.contains(pos));
    w.containers = containers;
    let player = if let Some(tag) = local {
        let mut p = Player::new(tag.text("Username").unwrap_or("Player"), &w);
        records::restore_player(&tag, &mut p)?;
        p.pos = w.clear_spawn(p.pos);
        p.prev_pos = p.pos;
        Some(p)
    } else {
        None
    };
    records::spawn_entities(&mut w, entities);
    Ok((w, player))
}

#[cfg(test)]
mod tests;
