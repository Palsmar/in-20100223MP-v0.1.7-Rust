//! Indev MP protocol 8. The stream is unframed: the opcode determines the
//! entire payload, including any padding and conditional fields.
mod codec;
#[cfg(test)]
mod tests;

use crate::Stack;
use codec::{invalid, Input, Output};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use glam::{IVec3, Vec3};
use std::io::{self, Read, Write};

pub const VERSION: u8 = 8;
const MAX_EXPLOSION: usize = 65536;

#[derive(Clone, Debug, PartialEq)]
pub enum Packet {
    Login(u8, String, String, u8),
    KeepAlive,
    LevelInit,
    Blocks(Vec<u8>, u8),
    // Width, depth, height, skylight subtraction, time, sky brightness.
    Finalize(i16, i16, i16, i32, i32, i32),
    Place(IVec3, u8, Stack),
    Block(IVec3, u8, u8),
    Spawn(IVec3),
    Flying(bool),
    Position(Vec3, f32, bool),
    Move(Vec3, f32, f32, f32, bool),
    Look(f32, f32, bool),
    Disconnect(String),
    Chat(String),
    UserType(u8),
    Time(i32, i32),
    Data(Vec<u8>, u8),
    // Author, name, created, cloud, sky, fog, cloud height, ground, water, fluid.
    Settings(String, String, i64, u32, u32, u32, i16, i16, i16, u8),
    Dig(u8, IVec3, u8),
    Switch(i16),
    Player(i32, String, IVec3, u8, u8, u16),
    Entity(i32),
    Teleport(i32, IVec3, u8, u8),
    EntityLook(i32, u8, u8),
    Relative(i32, IVec3),
    RelativeLook(i32, IVec3, u8, u8),
    Destroy(i32),
    Equipment(i32, i16, i16, i16),
    Arm(i32, u8),
    Close(u8),
    Open(u8, u8, String, u8),
    Slot(u8, i16, Stack),
    Items(u8, Vec<Stack>),
    Progress(u8, i16, i16),
    Click(u8, i16, u8, i16, bool, Stack),
    Transaction(u8, i16, bool),
    Collect(i32, i32),
    Health(i16),
    Item(i32, Stack, IVec3, IVec3, i32, i32),
    Vehicle(i32, u8, IVec3, i32, IVec3),
    Mob(i32, u8, IVec3, u8, u8, Vec<u8>),
    UseEntity(i32, i32, u8),
    Velocity(i32, IVec3),
    Metadata(i32, Vec<u8>),
    Status(i32, u8, i32, i32),
    Gamemode(u8),
    Revive(bool, i32),
    Painting(i32, String, IVec3, i32),
    Handshake(String),
    Creative(i16, Stack),
    Explosion(Vec3, f32, Vec<IVec3>),
    Fire(i32, i32),
    Microphone(i32, Vec<u8>),
    Sound(IVec3, i32),
}

impl Packet {
    pub fn read(r: &mut impl Read) -> io::Result<Self> {
        use Packet::*;
        Ok(match r.byte()? {
            0 => Login(r.byte()?, r.text()?, r.text()?, r.byte()?),
            1 => KeepAlive,
            2 => LevelInit,
            3 => Blocks(r.chunk()?, r.byte()?),
            4 => Finalize(
                r.short()?,
                r.short()?,
                r.short()?,
                r.int()?,
                r.int()?,
                r.int()?,
            ),
            5 => Place(r.tile()?, r.byte()?, r.stack()?),
            6 => Block(r.xyz()?, r.int()? as u8, r.int()? as u8),
            7 => Spawn(r.xyz()?),
            8 => Flying(r.flag()?),
            9 => {
                let (p, stance) = r.position()?;
                Position(p, stance, r.flag()?)
            }
            10 => {
                let (p, stance) = r.position()?;
                Move(p, stance, r.float()?, r.float()?, r.flag()?)
            }
            11 => Look(r.float()?, r.float()?, r.flag()?),
            12 => Disconnect(r.text()?),
            13 => Chat(r.utf()?),
            14 => UserType(r.byte()?),
            16 => Time(r.int()?, r.int()?),
            17 => Data(r.chunk()?, r.byte()?),
            18 => Settings(
                r.text()?,
                r.text()?,
                i64::from_be_bytes(r.array()?),
                r.int()? as u32,
                r.int()? as u32,
                r.int()? as u32,
                r.short()?,
                r.short()?,
                r.short()?,
                r.byte()?,
            ),
            19 => Dig(r.byte()?, r.tile()?, r.byte()?),
            20 => Switch(r.short()?),
            21 => Player(
                r.int()?,
                r.utf()?,
                r.xyz()?,
                r.byte()?,
                r.byte()?,
                r.short()? as u16,
            ),
            22 => Entity(r.int()?),
            23 => Teleport(r.int()?, r.xyz()?, r.byte()?, r.byte()?),
            24 => EntityLook(r.int()?, r.byte()?, r.byte()?),
            25 => Relative(r.int()?, r.delta()?),
            26 => RelativeLook(r.int()?, r.delta()?, r.byte()?, r.byte()?),
            27 => Destroy(r.int()?),
            28 => Equipment(r.int()?, r.short()?, r.short()?, r.short()?),
            29 => Arm(r.int()?, r.byte()?),
            30 => Close(r.byte()?),
            31 => Open(r.byte()?, r.byte()?, r.utf()?, r.byte()?),
            32 => Slot(r.byte()?, r.short()?, r.stack()?),
            33 => {
                let id = r.byte()?;
                let n = usize::try_from(r.short()?).map_err(|_| invalid("Negative window size"))?;
                Items(id, (0..n).map(|_| r.stack()).collect::<io::Result<_>>()?)
            }
            34 => Progress(r.byte()?, r.short()?, r.short()?),
            35 => Click(
                r.byte()?,
                r.short()?,
                r.byte()?,
                r.short()?,
                r.flag()?,
                r.stack()?,
            ),
            36 => Transaction(r.byte()?, r.short()?, r.flag()?),
            37 => Collect(r.int()?, r.int()?),
            38 => Health(r.short()?),
            39 => Item(
                r.int()?,
                r.item()?,
                r.xyz()?,
                r.delta()?,
                r.int()?,
                r.int()?,
            ),
            40 => {
                let (id, kind, pos, owner) = (r.int()?, r.byte()?, r.xyz()?, r.int()?);
                let vel = if owner > 0 {
                    r.velocity()?
                } else {
                    IVec3::ZERO
                };
                Vehicle(id, kind, pos, owner, vel)
            }
            41 => Mob(
                r.int()?,
                r.byte()?,
                r.xyz()?,
                r.byte()?,
                r.byte()?,
                r.metadata()?,
            ),
            42 => UseEntity(r.int()?, r.int()?, r.byte()?),
            43 => Velocity(r.int()?, r.velocity()?),
            44 => Metadata(r.int()?, r.metadata()?),
            45 => Status(r.int()?, r.byte()?, r.int()?, r.int()?),
            46 => Gamemode(r.byte()?),
            47 => Revive(r.flag()?, r.int()?),
            48 => Painting(r.int()?, r.text()?, r.xyz()?, r.int()?),
            49 => Handshake(r.text()?),
            50 => Creative(r.short()?, r.creative()?),
            51 => {
                let pos = Vec3::new(r.float()?, r.float()?, r.float()?);
                let size = r.float()?;
                let n = r.int()? as usize;
                if n > MAX_EXPLOSION {
                    return Err(invalid("Invalid explosion size"));
                }
                let base = pos.as_ivec3();
                let mut blocks = Vec::with_capacity(n);
                for _ in 0..n {
                    let d = r.delta()?;
                    blocks.push(IVec3::new(
                        base.x.wrapping_add(d.x),
                        base.y.wrapping_add(d.y),
                        base.z.wrapping_add(d.z),
                    ));
                }
                Explosion(pos, size, blocks)
            }
            54 => Fire(r.int()?, r.int()?),
            55 => Microphone(r.int()?, r.array::<1024>()?.to_vec()),
            56 => Sound(r.xyz()?, r.int()?),
            id => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Unknown packet id {id}"),
                ))
            }
        })
    }

    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        // Keep the opcode and payload together. Primitive fields are big-endian.
        macro_rules! fields {
            ($id:literal $(, $method:ident($($arg:expr),*))*) => {{
                w.byte($id)?;
                $(w.$method($($arg),*)?;)*
            }};
        }
        use Packet::*;
        match self {
            Login(v, name, pass, status) => {
                fields!(0, byte(*v), text(name), text(pass), byte(*status))
            }
            KeepAlive => fields!(1),
            LevelInit => fields!(2),
            Blocks(bytes, pct) => fields!(3, chunk(bytes), byte(*pct)),
            Finalize(x, z, y, sub, time, light) => fields!(
                4,
                short(*x),
                short(*z),
                short(*y),
                int(*sub),
                int(*time),
                int(*light)
            ),
            Place(pos, face, item) => fields!(5, tile(*pos), byte(*face), stack(*item)),
            Block(pos, id, meta) => fields!(6, xyz(*pos), int(*id as i32), int(*meta as i32)),
            Spawn(pos) => fields!(7, xyz(*pos)),
            Flying(ground) => fields!(8, byte(*ground as u8)),
            Position(pos, stance, ground) => {
                fields!(9, position(*pos, *stance), byte(*ground as u8))
            }
            Move(pos, stance, yaw, pitch, ground) => fields!(
                10,
                position(*pos, *stance),
                float(*yaw),
                float(*pitch),
                byte(*ground as u8)
            ),
            Look(yaw, pitch, ground) => {
                fields!(11, float(*yaw), float(*pitch), byte(*ground as u8))
            }
            Disconnect(reason) => fields!(12, text(reason)),
            Chat(msg) => fields!(13, utf(msg)),
            UserType(status) => fields!(14, byte(*status)),
            Time(time, sub) => fields!(16, int(*time), int(*sub)),
            Data(bytes, pct) => fields!(17, chunk(bytes), byte(*pct)),
            Settings(author, name, created, cloud, sky, fog, height, ground, water, fluid) => {
                fields!(
                    18,
                    text(author),
                    text(name),
                    write_all(&created.to_be_bytes()),
                    int(*cloud as i32),
                    int(*sky as i32),
                    int(*fog as i32),
                    short(*height),
                    short(*ground),
                    short(*water),
                    byte(*fluid)
                )
            }
            Dig(status, pos, face) => fields!(19, byte(*status), tile(*pos), byte(*face)),
            Switch(slot) => fields!(20, short(*slot)),
            Player(id, name, pos, yaw, pitch, held) => fields!(
                21,
                int(*id),
                utf(name),
                xyz(*pos),
                byte(*yaw),
                byte(*pitch),
                short(*held as i16)
            ),
            Entity(id) => fields!(22, int(*id)),
            Teleport(id, pos, yaw, pitch) => {
                fields!(23, int(*id), xyz(*pos), byte(*yaw), byte(*pitch))
            }
            EntityLook(id, yaw, pitch) => fields!(24, int(*id), byte(*yaw), byte(*pitch)),
            Relative(id, pos) => fields!(25, int(*id), delta(*pos)),
            RelativeLook(id, pos, yaw, pitch) => {
                fields!(26, int(*id), delta(*pos), byte(*yaw), byte(*pitch))
            }
            Destroy(id) => fields!(27, int(*id)),
            Equipment(id, slot, item, damage) => {
                fields!(28, int(*id), short(*slot), short(*item), short(*damage))
            }
            Arm(id, anim) => fields!(29, int(*id), byte(*anim)),
            Close(id) => fields!(30, byte(*id)),
            Open(id, kind, title, size) => {
                fields!(31, byte(*id), byte(*kind), utf(title), byte(*size))
            }
            Slot(id, slot, item) => fields!(32, byte(*id), short(*slot), stack(*item)),
            Items(id, items) => {
                let n = i16::try_from(items.len()).map_err(|_| invalid("Too many slots"))?;
                fields!(33, byte(*id), short(n));
                for &s in items {
                    w.stack(s)?;
                }
            }
            Progress(id, bar, value) => fields!(34, byte(*id), short(*bar), short(*value)),
            Click(id, slot, button, uid, shift, item) => fields!(
                35,
                byte(*id),
                short(*slot),
                byte(*button),
                short(*uid),
                byte(*shift as u8),
                stack(*item)
            ),
            Transaction(id, uid, ok) => fields!(36, byte(*id), short(*uid), byte(*ok as u8)),
            Collect(id, who) => fields!(37, int(*id), int(*who)),
            Health(value) => fields!(38, short(*value)),
            Item(id, item, pos, vel, yaw, pitch) => fields!(
                39,
                int(*id),
                item(*item),
                xyz(*pos),
                delta(*vel),
                int(*yaw),
                int(*pitch)
            ),
            Vehicle(id, kind, pos, owner, vel) => {
                fields!(40, int(*id), byte(*kind), xyz(*pos), int(*owner));
                if *owner > 0 {
                    w.velocity(*vel)?;
                }
            }
            Mob(id, kind, pos, yaw, pitch, meta) => fields!(
                41,
                int(*id),
                byte(*kind),
                xyz(*pos),
                byte(*yaw),
                byte(*pitch),
                metadata(meta)
            ),
            UseEntity(id, target, attack) => fields!(42, int(*id), int(*target), byte(*attack)),
            Velocity(id, v) => fields!(43, int(*id), velocity(*v)),
            Metadata(id, data) => fields!(44, int(*id), metadata(data)),
            Status(id, status, x, z) => fields!(45, int(*id), byte(*status), int(*x), int(*z)),
            Gamemode(mode) => fields!(46, byte(*mode)),
            Revive(ok, id) => fields!(47, byte(*ok as u8), int(*id)),
            Painting(id, title, pos, dir) => {
                fields!(48, int(*id), text(title), xyz(*pos), int(*dir))
            }
            Handshake(secret) => fields!(49, text(secret)),
            Creative(slot, item) => {
                fields!(50, short(*slot), stack(*item));
                // Every registered Indev Item (even ItemBlock) has maxDamage > 0,
                // so creative slots always include a nullable NBT length.
                if !item.empty() {
                    w.short(-1)?;
                }
            }
            Explosion(pos, size, blocks) => {
                if blocks.len() > MAX_EXPLOSION {
                    return Err(invalid("Too many explosion blocks"));
                }
                fields!(
                    51,
                    float(pos.x),
                    float(pos.y),
                    float(pos.z),
                    float(*size),
                    int(blocks.len() as i32)
                );
                let base = pos.as_ivec3();
                for &p in blocks {
                    w.delta(IVec3::new(
                        p.x.wrapping_sub(base.x),
                        p.y.wrapping_sub(base.y),
                        p.z.wrapping_sub(base.z),
                    ))?;
                }
            }
            Fire(id, ticks) => fields!(54, int(*id), int(*ticks)),
            Microphone(id, data) => fields!(55, int(*id), padded(data)),
            Sound(pos, kind) => fields!(56, xyz(*pos), int(*kind)),
        }
        Ok(())
    }
}

/// Java LevelLoader writes a signed big-endian length *inside* the gzip member.
pub fn compress(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let n = i32::try_from(bytes.len()).map_err(|_| invalid("Level too large"))?;
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(&n.to_be_bytes())?;
    gzip.write_all(bytes)?;
    gzip.finish()
}

pub(crate) fn inflate(bytes: &[u8], dest: &mut [u8]) -> io::Result<()> {
    let mut gzip = GzDecoder::new(bytes);
    if gzip.int()? as usize != dest.len() {
        return Err(invalid("Level size mismatch"));
    }
    gzip.read_exact(dest)?;
    // Read through the trailer (CRC and uncompressed length).
    if gzip.read(&mut [0])? != 0 {
        return Err(invalid("Extra level data"));
    }
    Ok(())
}

pub(crate) use codec::metadata_fields;
