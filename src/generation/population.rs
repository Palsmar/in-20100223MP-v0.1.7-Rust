use super::noise::Random;
use super::{GenOptions, HELL, PARADISE, WOODS};
use crate::{item, World};
use glam::{ivec3, IVec3};

fn surface(world: &World) -> Vec<i32> {
    let area = (world.width * world.depth) as usize;
    let mut sky = vec![0; area];
    for (y, layer) in world.blocks.chunks_exact(area).enumerate() {
        for (height, &tile) in sky.iter_mut().zip(layer) {
            if tile != 0 {
                *height = y as i32 + 1;
            }
        }
    }
    sky
}

fn find_spawn(world: &mut World, sky: &[i32]) -> IVec3 {
    let width = world.width / 2;
    let sites = width * (world.depth / 2);
    // The central rectangle always contains a power of two sites. An odd
    // stride visits every candidate once, even on very sparse floating maps.
    let mut site = world.range(sites);
    let stride = world.range(sites) | 1;
    let mut best = ivec3(
        world.width / 2,
        (world.height / 2).max(world.water_level + 1),
        world.depth / 2,
    );
    let mut best_score = 0;
    for _ in 0..sites {
        let x = site % width + world.width / 4;
        let z = site / width + world.depth / 4;
        site = (site + stride) % sites;
        let y = sky[(x + z * world.width) as usize];
        if y < 3
            || y < world.water_level
            || y + 3 >= world.height - 1
            || !item::opaque(world.get(ivec3(x, y - 1, z)))
        {
            continue;
        }
        let mut score = 0;
        for dz in -5..=3 {
            for dx in -3..=3 {
                let floor = ivec3(x + dx, y - 1, z + dz);
                let top = sky[(floor.x + floor.z * world.width) as usize];
                if top >= y
                    && item::opaque(world.get(floor))
                    && (top == y || (1..=4).all(|dy| world.get(floor + IVec3::Y * dy) == 0))
                {
                    score += 1;
                }
            }
        }
        if score > best_score {
            best = ivec3(x, y, z);
            best_score = score;
            if score == 7 * 9 {
                break;
            }
        }
    }
    best
}

fn house(world: &mut World, sky: &mut [i32]) {
    let spawn = find_spawn(world, sky);
    // Rust stores the feet cell. LevelGen's ySpawn is one block higher.
    world.spawn = spawn;
    for dx in -3i32..=3 {
        for dz in -5i32..=3 {
            let pos = spawn + ivec3(dx, 0, dz);
            let column = (pos.x + pos.z * world.width) as usize;
            if dz < -3 {
                // If no perfectly flat site existed, grade the two rows outside
                // the door as well so the best available site has a safe exit.
                if !item::opaque(world.get(pos - IVec3::Y)) {
                    world.set(pos - IVec3::Y, 3, 0);
                }
                for dy in 0..=3 {
                    world.set(pos + IVec3::Y * dy, 0, 0);
                }
                if sky[column] <= spawn.y + 4 {
                    sky[column] = spawn.y;
                }
                continue;
            }
            world.set(pos - IVec3::Y, 1, 0);
            for dy in 0..=3 {
                let door = dx == 0 && dz == -3 && dy < 2;
                let wall = dx.abs() == 3 || dz.abs() == 3 || dy == 3;
                world.set(pos + IVec3::Y * dy, if wall && !door { 5 } else { 0 }, 0);
            }
            sky[column] = sky[column].max(spawn.y + 4);
        }
    }
    world.set(spawn + ivec3(-2, 1, 0), 50, 1);
    world.set(spawn + ivec3(2, 1, 0), 50, 2);
}

/// Grow a tree at an empty site or replace a sapling. A failed attempt leaves
/// the original sapling and its growth metadata intact.
pub fn tree(world: &mut World, pos: IVec3, seed: u64) -> bool {
    grow_tree(world, pos, &mut Random::new(seed))
}

fn grow_tree(world: &mut World, pos: IVec3, random: &mut Random) -> bool {
    let height = 4 + random.int(3);
    if pos.y <= 0
        || pos.y >= world.height - height - 1
        || pos.x < 2
        || pos.x >= world.width - 2
        || pos.z < 2
        || pos.z >= world.depth - 2
        || !matches!(world.get(pos), 0 | 6)
        || !matches!(world.get(pos - IVec3::Y), 2 | 3)
    {
        return false;
    }
    for dy in 1..=height + 1 {
        let radius = if dy >= height - 1 { 2 } else { 1 };
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if world.get(pos + ivec3(dx, dy, dz)) != 0 {
                    return false;
                }
            }
        }
    }
    world.set(pos - IVec3::Y, 3, 0);
    for dy in 0..height {
        world.set(pos + IVec3::Y * dy, 17, 0);
    }
    for offset in -3i32..=0 {
        let radius = 1 - offset / 2;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx.abs() == radius && dz.abs() == radius && (random.int(2) == 0 || offset == 0) {
                    continue;
                }
                let leaf = pos + ivec3(dx, height + offset, dz);
                if !item::opaque(world.get(leaf)) {
                    world.set(leaf, 18, 0);
                }
            }
        }
    }
    true
}

// A patch consists of several independent random walks from a common origin.
fn patches(
    world: &mut World,
    random: &mut Random,
    count: usize,
    trees: bool,
    mut plant: impl FnMut(&mut World, IVec3),
) {
    let (walks, steps, spread, up, down) = if trees {
        (25, 20, 12, 3, 6)
    } else {
        (10, 10, 4, 2, 2)
    };
    for _ in 0..count {
        let center = ivec3(
            random.int(world.width),
            random.int(world.height),
            random.int(world.depth),
        );
        for _ in 0..walks {
            let mut p = center;
            for _ in 0..steps {
                p.x += random.int(spread) - random.int(spread);
                p.y += random.int(up) - random.int(down);
                p.z += random.int(spread) - random.int(spread);
                if world.contains(p) {
                    plant(world, p);
                }
            }
        }
    }
}

pub(super) fn populate(world: &mut World, opts: GenOptions, random: &mut Random) {
    // Level.createLighting starts with direct skylight only. Light propagation
    // and updates from trees do not run until the planting stages are over.
    let mut sky = surface(world);
    house(world, &mut sky);
    let area = sky.len();
    if opts.theme != HELL {
        for (column, &height) in sky.iter().enumerate() {
            if height > 0 {
                let top = &mut world.blocks[(height as usize - 1) * area + column];
                if *top == 3 {
                    *top = 2;
                }
            }
        }
    }
    let volume = world.blocks.len();
    let passes = if opts.theme == WOODS { 51 } else { 1 };
    // Level.growTrees uses an independent RNG from LevelGen's patch placement.
    let mut trees = Random::new(world.rand() as u64);
    patches(world, random, volume / 80000 * passes, true, |world, p| {
        grow_tree(world, p, &mut trees);
    });
    let flowers = if opts.theme == PARADISE { 1000 } else { 100 };
    for (tile, density) in [(37, flowers), (38, flowers), (39, 50), (40, 50)] {
        let count = (volume as u64 * density / 1_600_000) as usize;
        patches(world, random, count, false, |world, p| {
            if p.y == 0 || world.get(p) != 0 {
                return;
            }
            let soil = world.get(p - IVec3::Y);
            let exposed = p.y >= sky[(p.z * world.width + p.x) as usize];
            let can_stay = if tile < 39 {
                matches!(soil, 2 | 3) && exposed
            } else {
                item::opaque(soil) && (!exposed || world.sky_brightness <= 13)
            };
            if can_stay {
                world.set(p, tile, 0);
            }
        });
    }
}
