use super::noise::{Distorted, Octaves, Random};
use super::{GenOptions, FLAT, FLOATING, HELL, ISLAND, PARADISE, WOODS};
use crate::World;
use glam::Vec3;
use std::f32::consts::PI;
use std::sync::LazyLock;

struct Relief {
    low: Distorted,
    high: Distorted,
    selector: Octaves<6>,
    coast: Octaves<2>,
    erosion: Distorted,
    parity: Distorted,
}

impl Relief {
    fn new(random: &mut Random) -> Self {
        Self {
            low: Distorted::new(random),
            high: Distorted::new(random),
            selector: Octaves::new(random),
            coast: Octaves::new(random),
            erosion: Distorted::new(random),
            parity: Distorted::new(random),
        }
    }

    fn height(&self, x: f64, z: f64, edge_x: f64, edge_z: f64, island: bool) -> i32 {
        // The multiplications in the original raising pass are single precision.
        let u = (x as f32 * 1.3) as f64;
        let v = (z as f32 * 1.3) as f64;
        let mut h = self.low.at(u, v) / 6.0 - 4.0;
        if self.selector.at(x, z) <= 0.0 {
            h = h.max(self.high.at(u, v) / 5.0 + 10.0 - 4.0);
        }
        h /= 2.0;
        if island {
            let distance = (edge_x * edge_x + edge_z * edge_z).sqrt() * 1.2f32 as f64;
            let limit = self
                .coast
                .at((x as f32 * 0.05) as f64, (z as f32 * 0.05) as f64)
                / 4.0
                + 1.0;
            let d = distance.min(limit).max(edge_x.max(edge_z)).clamp(0.0, 1.0);
            let fade = d * d;
            h = h * (1.0 - fade) - fade * 10.0 + 5.0;
            if h < 0.0 {
                h -= h * h * 0.2f32 as f64;
            }
        } else if h < 0.0 {
            h *= 0.8;
        }
        let mut h = h as i32;
        if self.erosion.at(x * 2.0, z * 2.0) > 16.0 {
            let parity = i32::from(self.parity.at(x * 2.0, z * 2.0) > 0.0);
            h = (h - parity) / 2 * 2 + parity;
        }
        h
    }
}

// Raising, erosion, soiling and beach growth only depend on a single column.
// Construct the noises in LevelGen order, then evaluate the four passes together.
fn layer(world: &mut World, opts: GenOptions, random: &mut Random) {
    let (width, height, depth) = (world.width, world.height, world.depth);
    let area = width * depth;
    let sea = world.water_level;
    let relief = (opts.kind != FLAT).then(|| Relief::new(random));
    let soil = Octaves::<8>::new(random);
    let underside = Octaves::<8>::new(random);
    let sand = Octaves::<8>::new(random);
    let gravel = Octaves::<8>::new(random);
    let sand_height = if opts.theme == PARADISE {
        sea + 1
    } else {
        sea - 1
    };
    let threshold = match opts.theme {
        PARADISE => -32.0,
        HELL | WOODS => -8.0,
        _ if opts.kind == ISLAND => -8.0,
        _ => 8.0,
    };
    let edge = |coord: f64, extent: i32| (coord / (extent - 1) as f64 * 2.0 - 1.0).abs();
    for z in 0..depth {
        let v = z as f64;
        let edge_z = edge(v, depth);
        for x in 0..width {
            let u = x as f64;
            let edge_x = edge(u, width);
            let column = x + z * width;
            let dirt_top = sea
                + relief
                    .as_ref()
                    .map_or(0, |r| r.height(u, v, edge_x, edge_z, opts.kind == ISLAND));
            let stone_top = dirt_top + (soil.at(u, v) / 24.0) as i32 - 4;
            let top = dirt_top.max(stone_top);
            let mut bottom = 0;
            if opts.kind == FLOATING {
                let a = edge_x.max(edge_z);
                let fade = a * a * a;
                let n = underside.at(u * 2.3, v * 2.3) / 24.0;
                let base = (n.abs().sqrt() * n.signum() * 20.0) as i32 + sea;
                bottom = (base as f64 * (1.0 - fade) + fade * height as f64) as i32;
                if bottom > sea {
                    bottom = height;
                }
            }
            for y in bottom.max(0)..=top.min(height - 1) {
                let tile = &mut world.blocks[(column + y * area) as usize];
                if *tile == 0 {
                    *tile = if y <= stone_top { 1 } else { 3 };
                }
            }
            let surface = top.clamp(1, height - 2);
            let index = (column + surface * area) as usize;
            let above = world.blocks[index + area as usize];
            if surface < sea && matches!(above, 0 | 8 | 9) && gravel.at(u, v) > 12.0 {
                world.blocks[index] = 13;
            }
            if surface <= sand_height
                && above == 0
                && world.blocks[index] != 0
                && sand.at(u, v) > threshold
            {
                world.blocks[index] = if opts.theme == HELL { 2 } else { 12 };
            }
        }
    }
}

pub(super) fn raise(world: &mut World, opts: GenOptions, random: &mut Random) {
    let layers = if opts.kind == FLOATING {
        (world.height - 64) / 48 + 1
    } else {
        1
    };
    for i in 0..layers {
        world.water_level = world.height - 32 - i * 48;
        world.ground_level = world.water_level - 2;
        layer(world, opts, random);
    }
}

fn replace_stone(world: &mut World, center: Vec3, radius: f32, tile: u8) {
    let min = (center - radius).as_ivec3().max(glam::IVec3::ONE);
    let max = (center + radius).as_ivec3().min(glam::ivec3(
        world.width - 2,
        world.height - 2,
        world.depth - 2,
    ));
    let radius_sq = radius * radius;
    for y in min.y..=max.y {
        let dy = y as f32 - center.y;
        for z in min.z..=max.z {
            let dz = z as f32 - center.z;
            let row = (y * world.depth + z) * world.width;
            for x in min.x..=max.x {
                let dx = x as f32 - center.x;
                let index = (row + x) as usize;
                if dx * dx + dy * dy * 2.0 + dz * dz < radius_sq && world.blocks[index] == 1 {
                    world.blocks[index] = tile;
                }
            }
        }
    }
}

// Caves and ore veins both follow twisting paths of flattened ellipsoids.
pub(super) fn carve(world: &mut World, random: &mut Random) {
    // Mth uses a quantized sine table, including for the cosine phase offset.
    static SINE: LazyLock<Box<[f32]>> = LazyLock::new(|| {
        (0..65536)
            .map(|i| (i as f64 * std::f64::consts::TAU / 65536.0).sin() as f32)
            .collect()
    });
    let table = &*SINE;
    let sin = |a: f32| table[(a * 10430.378) as i32 as usize & 65535];
    let cos = |a: f32| table[(a * 10430.378 + 16384.0) as i32 as usize & 65535];
    let height = world.height;
    let frequency = world.blocks.len() / 16384;
    for (tile, count, size, ceiling) in [
        (0, 2, 0.0, height),
        (16, 10, 10.0, height * 4 / 5),
        (15, 8, 8.0, height * 3 / 5),
        (14, 5, 6.0, height * 2 / 5),
        (56, 8, 2.0, height / 5),
    ] {
        let cave = tile == 0;
        for _ in 0..frequency * count {
            let mut pos = Vec3::new(
                random.float() * world.width as f32,
                random.float() * height as f32,
                random.float() * world.depth as f32,
            );
            if pos.y > ceiling as f32 {
                continue;
            }
            let len = random.float() + random.float();
            let len = if cave {
                len * 200.0
            } else {
                len * 75.0 * size / 100.0
            } as i32;
            let mut yaw = random.float() * PI * 2.0;
            let mut pitch = random.float() * PI * 2.0;
            let (mut yaw_vel, mut pitch_vel) = (0.0, 0.0);
            let thickness = if cave {
                random.float() * random.float()
            } else {
                0.0
            };
            for step in 0..len {
                pos.x += sin(yaw) * cos(pitch);
                pos.z += cos(yaw) * cos(pitch);
                pos.y += sin(pitch);
                yaw += yaw_vel * 0.2;
                yaw_vel = yaw_vel * 0.9 + random.float() - random.float();
                pitch = (pitch + pitch_vel * 0.5) * 0.5;
                pitch_vel =
                    pitch_vel * (if cave { 0.75 } else { 0.9 }) + random.float() - random.float();
                if cave && random.float() < 0.25 {
                    continue;
                }
                let wave = sin(step as f32 * PI / len as f32);
                if cave {
                    let mut jitter = || (random.float() * 4.0 - 2.0) * 0.2;
                    let center = pos + Vec3::new(jitter(), jitter(), jitter());
                    let depth = (height as f32 - center.y) / height as f32;
                    let radius = wave * (1.2 + (depth * 3.5 + 1.0) * thickness);
                    replace_stone(world, center, radius, 0);
                } else {
                    replace_stone(world, pos, wave * size / 100.0 + 1.0, tile);
                }
            }
        }
    }
}
