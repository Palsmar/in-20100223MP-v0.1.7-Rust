use crate::Stack;
use glam::{IVec3, Vec3};
use std::io::{self, Read, Write};

pub(super) fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

// Charset.forName("Cp437"); the low half, including controls, is ASCII.
const HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ',
    'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ',
    'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕',
    '╣', '║', '╗', '╝', '╜', '╛', '┐', '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦',
    '╠', '═', '╬', '╧', '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐',
    '▀', 'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', '≡', '±',
    '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{a0}',
];

fn field_len(header: u8) -> io::Result<usize> {
    match header >> 5 {
        0 => Ok(1),
        1 => Ok(2),
        2 | 3 => Ok(4),
        5 => Ok(5),
        _ => Err(invalid("Unsupported DataWatcher type")),
    }
}

// Only a header byte of 127 ends metadata; payloads may contain any byte.
pub(crate) fn metadata_fields(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let (&header, rest) = data.split_first()?;
        if header == 127 {
            return None;
        }
        let len = field_len(header).ok()?;
        let payload = rest.get(..len)?;
        data = &rest[len..];
        Some((header, payload))
    })
}

pub(super) trait Input: Read {
    fn array<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    fn byte(&mut self) -> io::Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    fn flag(&mut self) -> io::Result<bool> {
        Ok(self.byte()? != 0)
    }
    fn short(&mut self) -> io::Result<i16> {
        Ok(i16::from_be_bytes(self.array()?))
    }
    fn int(&mut self) -> io::Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }
    fn float(&mut self) -> io::Result<f32> {
        let v = f32::from_be_bytes(self.array()?);
        if !v.is_finite() {
            return Err(invalid("Non-finite network coordinate"));
        }
        Ok(v)
    }
    fn xyz(&mut self) -> io::Result<IVec3> {
        Ok(IVec3::new(self.int()?, self.int()?, self.int()?))
    }
    fn tile(&mut self) -> io::Result<IVec3> {
        Ok(IVec3::new(self.int()?, self.byte()? as i32, self.int()?))
    }
    fn delta(&mut self) -> io::Result<IVec3> {
        Ok(IVec3::from_array(self.array()?.map(|n| n as i8 as i32)))
    }
    fn velocity(&mut self) -> io::Result<IVec3> {
        Ok(IVec3::new(
            self.short()? as i32,
            self.short()? as i32,
            self.short()? as i32,
        ))
    }
    fn position(&mut self) -> io::Result<(Vec3, f32)> {
        let (x, y, stance, z) = (self.float()?, self.float()?, self.float()?, self.float()?);
        Ok((Vec3::new(x, y, z), stance))
    }
    fn text(&mut self) -> io::Result<String> {
        let buf = self.array::<64>()?;
        let Some(start) = buf.iter().position(|&b| b > 32) else {
            return Ok(String::new());
        };
        let end = buf.iter().rposition(|&b| b > 32).unwrap();
        Ok(buf[start..=end]
            .iter()
            .map(|&b| {
                if b.is_ascii() {
                    b as char
                } else {
                    HIGH[(b - 128) as usize]
                }
            })
            .collect())
    }
    fn utf(&mut self) -> io::Result<String> {
        let mut bytes = vec![0; u16::from_be_bytes(self.array()?) as usize];
        self.read_exact(&mut bytes)?;
        match String::from_utf8(bytes) {
            Ok(s) => Ok(s),
            Err(e) => cesu8::from_java_cesu8(e.as_bytes())
                .map(|s| s.into_owned())
                .map_err(|_| invalid("Invalid Java UTF string")),
        }
    }
    fn chunk(&mut self) -> io::Result<Vec<u8>> {
        let len = self.short()? as usize;
        if len > 1024 {
            return Err(invalid("Invalid level chunk size"));
        }
        let bytes = self.array::<1024>()?;
        Ok(bytes[..len].to_vec())
    }
    fn item(&mut self) -> io::Result<Stack> {
        Ok(Stack {
            id: self.short()? as u16,
            count: self.byte()?,
            damage: self.short()? as u16,
        })
    }
    fn stack(&mut self) -> io::Result<Stack> {
        let id = self.short()?;
        if id < 0 {
            return Ok(Stack::default());
        }
        Ok(Stack {
            id: id as u16,
            count: self.byte()?,
            damage: self.short()? as u16,
        })
    }
    fn creative(&mut self) -> io::Result<Stack> {
        let id = self.short()?;
        if id < 0 {
            return Ok(Stack::default());
        }
        let item = Stack {
            id: id as u16,
            count: self.byte()?,
            damage: self.short()? as u16,
        };
        // ItemStack in this version has no gameplay use for the optional tag.
        // Consume its length-delimited compressed bytes without inflating them.
        let n = self.short()?;
        if n > 0 && io::copy(&mut (&mut *self).take(n as u64), &mut io::sink())? != n as u64 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(item)
    }
    fn metadata(&mut self) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        for _ in 0..=32 {
            let header = self.byte()?;
            data.push(header);
            if header == 127 {
                return Ok(data);
            }
            let start = data.len();
            data.resize(start + field_len(header)?, 0);
            self.read_exact(&mut data[start..])?;
        }
        Err(invalid("Too many DataWatcher fields"))
    }
}
impl<T: Read> Input for T {}

pub(super) trait Output: Write {
    fn byte(&mut self, n: u8) -> io::Result<()> {
        self.write_all(&[n])
    }
    fn short(&mut self, n: i16) -> io::Result<()> {
        self.write_all(&n.to_be_bytes())
    }
    fn int(&mut self, n: i32) -> io::Result<()> {
        self.write_all(&n.to_be_bytes())
    }
    fn float(&mut self, n: f32) -> io::Result<()> {
        self.write_all(&n.to_be_bytes())
    }
    fn xyz(&mut self, p: IVec3) -> io::Result<()> {
        self.int(p.x)?;
        self.int(p.y)?;
        self.int(p.z)
    }
    fn tile(&mut self, p: IVec3) -> io::Result<()> {
        self.int(p.x)?;
        self.byte(p.y as u8)?;
        self.int(p.z)
    }
    fn delta(&mut self, p: IVec3) -> io::Result<()> {
        self.write_all(&[p.x as u8, p.y as u8, p.z as u8])
    }
    fn velocity(&mut self, v: IVec3) -> io::Result<()> {
        self.short(v.x as i16)?;
        self.short(v.y as i16)?;
        self.short(v.z as i16)
    }
    fn position(&mut self, p: Vec3, stance: f32) -> io::Result<()> {
        self.float(p.x)?;
        self.float(p.y)?;
        self.float(stance)?;
        self.float(p.z)
    }
    fn text(&mut self, text: &str) -> io::Result<()> {
        let mut buf = [32; 64];
        for (byte, ch) in buf.iter_mut().zip(text.chars()) {
            *byte = if ch.is_ascii() {
                ch as u8
            } else {
                HIGH.iter()
                    .position(|&c| c == ch)
                    .map_or(b'?', |i| i as u8 + 128)
            };
        }
        self.write_all(&buf)
    }
    fn utf(&mut self, text: &str) -> io::Result<()> {
        let data = cesu8::to_java_cesu8(text);
        let n = u16::try_from(data.len()).map_err(|_| invalid("Java UTF string too long"))?;
        self.write_all(&n.to_be_bytes())?;
        self.write_all(&data)
    }
    fn padded(&mut self, data: &[u8]) -> io::Result<()> {
        if data.len() > 1024 {
            return Err(invalid("Oversized data packet"));
        }
        self.write_all(data)?;
        self.write_all(&[0; 1024][data.len()..])
    }
    fn chunk(&mut self, data: &[u8]) -> io::Result<()> {
        self.short(data.len() as i16)?;
        self.padded(data)
    }
    fn item(&mut self, item: Stack) -> io::Result<()> {
        self.short(item.id as i16)?;
        self.byte(item.count)?;
        self.short(item.damage as i16)
    }
    fn stack(&mut self, item: Stack) -> io::Result<()> {
        if item.empty() {
            self.short(-1)
        } else if item.id > i16::MAX as u16 {
            Err(invalid("Invalid item id"))
        } else {
            self.item(item)
        }
    }
    fn metadata(&mut self, data: &[u8]) -> io::Result<()> {
        let mut used = 0;
        for (_, value) in metadata_fields(data).take(32) {
            used += 1 + value.len();
        }
        if data.get(used..) != Some(&[127][..]) {
            return Err(invalid("Invalid DataWatcher list"));
        }
        self.write_all(data)
    }
}
impl<T: Write> Output for T {}
