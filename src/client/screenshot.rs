use glam::IVec3;
use indev::{item, World};
use macroquad::prelude::{Image, ImageFormat};
#[cfg(not(target_arch = "wasm32"))]
use std::fs;
use std::io::{self, BufWriter, Write};

// F7 renders one 16-pixel tile per block. A huge long level would otherwise
// require over half a gigabyte just for the output pixel buffer.
const STRIP: i32 = 128;
struct Strip<'a> {
    atlas: &'a [u8],
    rgb: Vec<u8>,
    stride: usize,
    y0: i32,
}
impl Strip<'_> {
    fn pixel(&mut self, xy: (i32, i32), tile: u8, u: i32, v: i32, shade: f32, id: u8) {
        let (x, y) = xy;
        if !(self.y0..self.y0 + STRIP).contains(&y) {
            return;
        }
        let dest = (y - self.y0) as usize * self.stride + x as usize * 3;
        let s = tile as usize;
        let src = ((s / 16 * 16 + v as usize) * 256 + s % 16 * 16 + u as usize) * 4;
        let color = match id {
            8 | 9 => [44, 82, 227, 150],
            10 | 11 => [255, 103, 10, 255],
            _ => self.atlas[src..src + 4].try_into().unwrap(),
        };
        let a = color[3] as f32 / 255.;
        for (c, &k) in color[..3].iter().enumerate() {
            let old = self.rgb[dest + c] as f32;
            self.rgb[dest + c] = (old + (k as f32 * shade - old) * a) as u8;
        }
    }
    fn cube(&mut self, w: &World, p: IVec3, id: u8, x: i32, y: i32) {
        let meta = w.meta(p);
        let y = y + if id == 44 { 8 } else { 0 };
        if matches!(id, 6 | 37..=40 | 50 | 51 | 55 | 59) {
            let tile = item::texture(id, 2, meta);
            let shade = w.brightness(p);
            for v in 0..16 {
                for u in 0..16 {
                    self.pixel((x + u - 8, y + v), tile, u, v, shade, id);
                }
            }
            return;
        }
        for (face, dir, factor) in [
            (1, IVec3::Y, 1.),
            (2, IVec3::NEG_Z, 0.8),
            (5, IVec3::X, 0.6),
        ] {
            let b = w.get(p + dir);
            if item::opaque(b) || b == id && matches!(id, 8..=11 | 20) {
                continue;
            }
            let tile = item::texture(id, face, meta);
            let shade = factor * w.brightness(p + dir);
            for v in 0..16 {
                for u in 0..16 {
                    let xy = match face {
                        1 => (x + u + v - 16, y + (u + 15 - v) / 2 - 8),
                        2 => (x + u - 16, y + v + u / 2),
                        _ => (x + u, y + v + 7 - u / 2),
                    };
                    if face == 1 || id != 44 || v < 8 {
                        self.pixel(xy, tile, u, v, shade, id);
                    }
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn isometric(w: &World) -> io::Result<String> {
    fs::create_dir_all("screenshots")?;
    let (path, file) = (0..)
        .find_map(|i| {
            let path = format!("screenshots/mc_map_{i:04}.png");
            match fs::File::create_new(&path) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                other => Some(other.map(|f| (path, f))),
            }
        })
        .unwrap()?;
    render(w, file)?;
    Ok(path)
}

#[cfg(target_arch = "wasm32")]
pub fn isometric(w: &World) -> io::Result<String> {
    let mut png = Vec::new();
    render(w, &mut png)?;
    crate::web::download_map(&png);
    Ok("mc_map.png".into())
}

fn render(w: &World, file: impl Write) -> io::Result<()> {
    let width = (w.width + w.depth) * 16;
    let height = w.height * 16 + width / 2;
    let mut enc = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header()?;
    let mut stream = writer.stream_writer()?;
    let atlas =
        Image::from_file_with_format(asset!("terrain.png"), Some(ImageFormat::Png)).unwrap();
    let mut strip = Strip {
        atlas: &atlas.bytes,
        rgb: vec![0; (width * STRIP * 3) as usize],
        stride: width as usize * 3,
        y0: 0,
    };
    let sky = w.sky_color.to_be_bytes();
    for first in (0..height).step_by(STRIP as usize) {
        strip.y0 = first;
        for pixel in strip.rgb.chunks_exact_mut(3) {
            pixel.copy_from_slice(&sky[1..]);
        }
        for x in 0..w.width {
            for z in (0..w.depth).rev() {
                let sx = (x + z + 1) * 16;
                let base = (x - z + w.depth) * 8 + (w.height - 1) * 16;
                let lo = ((base - first - STRIP - 8).div_euclid(16) + 1).max(0);
                let hi = ((base - first + 23).div_euclid(16) + 1).min(w.height);
                for y in lo..hi {
                    let p = IVec3::new(x, y, z);
                    let id = w.get(p);
                    if id != 0 {
                        strip.cube(w, p, id, sx, base - y * 16);
                    }
                }
            }
        }
        stream.write_all(&strip.rgb[..strip.stride * (height - first).min(STRIP) as usize])?;
    }
    stream.finish()?;
    writer.finish()?;
    Ok(())
}
