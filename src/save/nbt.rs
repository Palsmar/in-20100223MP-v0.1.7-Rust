//! Indev's `NBTBase` and `NBTTagString` use ordinary UTF-8 with a signed
//! short length, not DataInput.readUTF's modified UTF-8. Stream the two
//! root record lists so we only retain one entity's NBT at a time.
use super::{invalid, MAX_RECORDS, MAX_VOXELS};
use std::collections::HashMap;
use std::io::{self, Read, Write};

const MAX_TAGS: usize = 4096; // per map section, entity, tile entity or player
const MAX_DEPTH: usize = 24;
const BYTE: u8 = 1;
const SHORT: u8 = 2;
const INT: u8 = 3;
const LONG: u8 = 4;
const FLOAT: u8 = 5;
const DOUBLE: u8 = 6;
const BYTE_ARRAY: u8 = 7;
const STRING: u8 = 8;
const LIST: u8 = 9;
const COMPOUND: u8 = 10;

#[derive(Default)]
pub(super) struct Compound(HashMap<String, Tag>);

enum Tag {
    Integer(i64),
    Float(f32),
    Array(Vec<u8>),
    Text(String),
    List(Vec<Tag>),
    Compound(Compound),
}

impl Compound {
    pub fn long(&self, key: &str, default: i64) -> i64 {
        match self.0.get(key) {
            Some(Tag::Integer(v)) => *v,
            _ => default,
        }
    }

    pub fn int(&self, key: &str, default: i32) -> i32 {
        self.long(key, default.into()) as i32
    }

    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.int(key, default as i32) != 0
    }

    pub fn float(&self, key: &str) -> f32 {
        match self.0.get(key) {
            Some(Tag::Float(v)) => *v,
            _ => 0.0,
        }
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.0.get(key)? {
            Tag::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn compound(&self, key: &str) -> Option<&Self> {
        match self.0.get(key)? {
            Tag::Compound(c) => Some(c),
            _ => None,
        }
    }

    fn list(&self, key: &str) -> Option<&[Tag]> {
        match self.0.get(key)? {
            Tag::List(list) => Some(list),
            _ => None,
        }
    }

    pub fn records(&self, key: &str) -> impl Iterator<Item = &Self> {
        self.list(key)
            .unwrap_or_default()
            .iter()
            .filter_map(|value| match value {
                Tag::Compound(c) => Some(c),
                _ => None,
            })
    }

    pub fn floats<const N: usize>(&self, key: &str) -> io::Result<[f32; N]> {
        let mut out = [0.0; N];
        let list = self
            .list(key)
            .filter(|v| v.len() == N)
            .ok_or_else(|| invalid("missing or malformed entity vector"))?;
        for (v, tag) in out.iter_mut().zip(list) {
            *v = match tag {
                Tag::Float(n) if n.is_finite() => *n,
                _ => return Err(invalid("invalid coordinate or angle")),
            };
        }
        Ok(out)
    }

    pub fn spawn(&self) -> io::Result<[i32; 3]> {
        let mut out = [0; 3];
        let list = self
            .list("Spawn")
            .filter(|v| v.len() == 3)
            .ok_or_else(|| invalid("missing or malformed spawn"))?;
        for (v, tag) in out.iter_mut().zip(list) {
            *v = match tag {
                Tag::Integer(n) => {
                    i32::try_from(*n).map_err(|_| invalid("invalid spawn coordinate"))?
                }
                _ => return Err(invalid("invalid spawn list type")),
            };
        }
        Ok(out)
    }

    pub fn take_array(&mut self, key: &str, size: usize) -> io::Result<Option<Vec<u8>>> {
        match self.0.remove(key) {
            Some(Tag::Array(bytes)) if bytes.len() == size => Ok(Some(bytes)),
            None => Ok(None),
            _ => Err(invalid("block array does not match map dimensions")),
        }
    }
}

pub(super) struct Input<'a> {
    reader: &'a mut dyn Read,
    tags_left: usize,
    max_array: usize,
}

impl<'a> Input<'a> {
    pub fn root(reader: &'a mut dyn Read, limit: usize) -> io::Result<Self> {
        let mut r = Self {
            reader,
            tags_left: MAX_TAGS,
            max_array: limit.min(MAX_VOXELS),
        };
        if r.byte()? != COMPOUND {
            return Err(invalid("NBT root must be a compound"));
        }
        r.utf()?;
        Ok(r)
    }

    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut b = [0; N];
        self.reader.read_exact(&mut b)?;
        Ok(b)
    }

    fn byte(&mut self) -> io::Result<u8> {
        Ok(self.bytes::<1>()?[0])
    }

    fn utf(&mut self) -> io::Result<String> {
        let len = i16::from_be_bytes(self.bytes()?);
        let mut bytes =
            vec![0; usize::try_from(len).map_err(|_| invalid("negative UTF-8 length"))?];
        self.reader.read_exact(&mut bytes)?;
        String::from_utf8(bytes).map_err(|_| invalid("invalid UTF-8 in NBT"))
    }

    fn length(&mut self, max: usize) -> io::Result<usize> {
        let len = i32::from_be_bytes(self.bytes()?) as usize;
        if len > max {
            return Err(invalid("negative or excessive NBT length"));
        }
        Ok(len)
    }

    pub fn field(&mut self) -> io::Result<Option<(u8, String)>> {
        let kind = self.byte()?;
        if kind == 0 {
            return Ok(None);
        }
        Ok(Some((kind, self.utf()?)))
    }

    pub fn section(&mut self, kind: u8) -> io::Result<Compound> {
        if kind != COMPOUND {
            return Err(invalid("expected a compound section"));
        }
        self.record()
    }

    pub fn record(&mut self) -> io::Result<Compound> {
        self.tags_left = MAX_TAGS;
        self.compound(0)
    }

    pub fn records(
        &mut self,
        kind: u8,
        mut visit: impl FnMut(Compound) -> io::Result<()>,
    ) -> io::Result<()> {
        if kind != LIST {
            return Err(invalid("expected a record list"));
        }
        let item = self.byte()?;
        let len = self.length(MAX_RECORDS)?;
        // Java marks an empty list as TAG_Byte, regardless of its intended type.
        if len > 0 && item != COMPOUND {
            return Err(invalid("expected compound records"));
        }
        for _ in 0..len {
            visit(self.record()?)?;
        }
        Ok(())
    }

    pub fn discard(&mut self, kind: u8) -> io::Result<()> {
        self.tags_left = MAX_TAGS;
        self.read_tag(kind, 0).map(drop)
    }

    fn compound(&mut self, depth: usize) -> io::Result<Compound> {
        let mut record = Compound::default();
        while let Some((kind, key)) = self.field()? {
            let tag = self.read_tag(kind, depth)?;
            if record.0.insert(key, tag).is_some() {
                return Err(invalid("duplicate compound field"));
            }
        }
        Ok(record)
    }

    fn read_tag(&mut self, kind: u8, depth: usize) -> io::Result<Tag> {
        if depth > MAX_DEPTH || self.tags_left == 0 {
            return Err(invalid("excessive NBT nesting or tag count"));
        }
        self.tags_left -= 1;
        Ok(match kind {
            BYTE => Tag::Integer(self.byte()? as i8 as i64),
            SHORT => Tag::Integer(i16::from_be_bytes(self.bytes()?).into()),
            INT => Tag::Integer(i32::from_be_bytes(self.bytes()?).into()),
            LONG => Tag::Integer(i64::from_be_bytes(self.bytes()?)),
            FLOAT => Tag::Float(f32::from_be_bytes(self.bytes()?)),
            DOUBLE => Tag::Float(f64::from_be_bytes(self.bytes()?) as f32),
            BYTE_ARRAY => {
                let size = self.length(self.max_array)?;
                let mut bytes = vec![0; size];
                self.reader.read_exact(&mut bytes)?;
                Tag::Array(bytes)
            }
            STRING => Tag::Text(self.utf()?),
            LIST => {
                let item = self.byte()?;
                let len = self.length(self.tags_left)?;
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.read_tag(item, depth + 1)?);
                }
                Tag::List(values)
            }
            COMPOUND => Tag::Compound(self.compound(depth + 1)?),
            _ => return Err(invalid("unknown Indev NBT tag type")),
        })
    }
}

pub(super) struct Output<'a> {
    writer: &'a mut dyn Write,
    remaining: usize,
}

impl<'a> Output<'a> {
    pub fn new(writer: &'a mut dyn Write, limit: usize) -> Self {
        Self {
            writer,
            remaining: limit,
        }
    }

    pub fn raw(&mut self, data: &[u8]) -> io::Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(data.len())
            .ok_or_else(|| invalid("save exceeds expanded size limit"))?;
        self.writer.write_all(data)
    }

    fn utf(&mut self, text: &str) -> io::Result<()> {
        let len =
            i16::try_from(text.len()).map_err(|_| invalid("UTF-8 string too long for Indev"))?;
        self.raw(&len.to_be_bytes())?;
        self.raw(text.as_bytes())
    }

    fn named(&mut self, kind: u8, name: &str) -> io::Result<()> {
        self.raw(&[kind])?;
        self.utf(name)
    }

    pub fn compound(&mut self, name: &str) -> io::Result<()> {
        self.named(COMPOUND, name)
    }
    pub fn end(&mut self) -> io::Result<()> {
        self.raw(&[0])
    }

    pub fn byte(&mut self, name: &str, value: u8) -> io::Result<()> {
        self.named(BYTE, name)?;
        self.raw(&[value])
    }

    pub fn short(&mut self, name: &str, value: i32) -> io::Result<()> {
        self.named(SHORT, name)?;
        self.raw(&(value as i16).to_be_bytes())
    }

    pub fn int(&mut self, name: &str, value: i32) -> io::Result<()> {
        self.named(INT, name)?;
        self.raw(&value.to_be_bytes())
    }

    pub fn long(&mut self, name: &str, value: i64) -> io::Result<()> {
        self.named(LONG, name)?;
        self.raw(&value.to_be_bytes())
    }

    pub fn float(&mut self, name: &str, value: f32) -> io::Result<()> {
        self.named(FLOAT, name)?;
        self.raw(&value.to_be_bytes())
    }

    pub fn text(&mut self, name: &str, value: &str) -> io::Result<()> {
        self.named(STRING, name)?;
        self.utf(value)
    }

    pub fn array_header(&mut self, name: &str, len: usize) -> io::Result<()> {
        self.named(BYTE_ARRAY, name)?;
        self.raw(&(len as i32).to_be_bytes())
    }

    pub fn array(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        self.array_header(name, data.len())?;
        self.raw(data)
    }

    fn list(&mut self, name: &str, kind: u8, len: usize) -> io::Result<()> {
        if len > MAX_RECORDS {
            return Err(invalid("too many records to save"));
        }
        self.named(LIST, name)?;
        self.raw(&[if len == 0 { BYTE } else { kind }])?;
        self.raw(&(len as i32).to_be_bytes())
    }

    pub fn records(&mut self, name: &str, len: usize) -> io::Result<()> {
        self.list(name, COMPOUND, len)
    }

    pub fn ints(&mut self, name: &str, values: &[i32]) -> io::Result<()> {
        self.list(name, INT, values.len())?;
        for n in values {
            self.raw(&n.to_be_bytes())?;
        }
        Ok(())
    }

    pub fn floats(&mut self, name: &str, values: &[f32]) -> io::Result<()> {
        self.list(name, FLOAT, values.len())?;
        for n in values {
            self.raw(&n.to_be_bytes())?;
        }
        Ok(())
    }
}
