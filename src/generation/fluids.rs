use super::noise::Random;
use super::{GenOptions, FLOATING, HELL, ISLAND};
use crate::World;
use std::ops::Range;

// A fill travels sideways and down, never up. Keep only the changed runs for
// small pools so a rejected probe can be undone without another flood search.
#[derive(Default)]
struct Flood {
    pending: Vec<usize>,
    changed: Vec<Range<usize>>,
}

impl Flood {
    fn fill(&mut self, world: &mut World, start: usize, fluid: u8, enclosed: bool) {
        let blocks = &mut world.blocks;
        if blocks[start] != 0 {
            return;
        }
        let (width, depth) = (world.width as usize, world.depth as usize);
        let area = width * depth;
        self.pending.clear();
        self.changed.clear();
        self.pending.push(start);
        let mut volume = 0;
        while let Some(index) = self.pending.pop() {
            if blocks[index] != 0 {
                continue;
            }
            let y = index / area;
            let z = index / width % depth;
            let row = index - index % width;
            let mut left = index;
            let mut right = index + 1;
            while left > row && blocks[left - 1] == 0 {
                left -= 1;
            }
            while right < row + width && blocks[right] == 0 {
                right += 1;
            }
            let size = right - left;
            if enclosed {
                volume += size;
                if volume >= 640
                    || left == row
                    || right == row + width
                    || y == 0
                    || y + 1 == world.height as usize
                    || z == 0
                    || z + 1 == depth
                {
                    for run in self.changed.drain(..) {
                        blocks[run].fill(0);
                    }
                    return;
                }
                self.changed.push(left..right);
            }
            blocks[left..right].fill(fluid);
            let mut add_runs = |from: usize| {
                let mut air = false;
                for i in from..from + size {
                    let next = blocks[i] == 0;
                    if next && !air {
                        self.pending.push(i);
                    }
                    air = next;
                }
            };
            if z > 0 {
                add_runs(left - width);
            }
            if z + 1 < depth {
                add_runs(left + width);
            }
            if y > 0 {
                add_runs(left - area);
            }
        }
    }
}

pub(super) fn fill(world: &mut World, opts: GenOptions, random: &mut Random) {
    let mut flood = Flood::default();
    let (width, height, depth) = (world.width, world.height, world.depth);
    let index = |x, y, z| ((y * depth + z) * width + x) as usize;
    // Four draws bias the lava pockets toward the bottom of the lowest layer.
    for _ in 0..world.blocks.len() / 2000 {
        let x = random.int(width);
        let mut y = random.int(world.ground_level);
        for _ in 1..4 {
            y = y.min(random.int(world.ground_level));
        }
        let z = random.int(depth);
        flood.fill(world, index(x, y, z), 11, true);
    }
    match opts.kind {
        FLOATING => {
            world.ground_level = -128;
            world.water_level = if opts.theme == HELL { -16 } else { -127 };
        }
        ISLAND => world.ground_level = world.water_level - 9,
        _ => {
            world.ground_level = world.water_level + 1;
            world.water_level = world.ground_level - 16;
        }
    }
    let fluid = world.default_fluid + 1;
    for _ in 0..world.blocks.len() / 1000 {
        let start = index(random.int(width), random.int(height), random.int(depth));
        flood.fill(world, start, fluid, true);
    }
    if opts.kind != FLOATING {
        let y = world.water_level - 1;
        for x in 0..width {
            flood.fill(world, index(x, y, 0), fluid, false);
            flood.fill(world, index(x, y, depth - 1), fluid, false);
        }
        for z in 0..depth {
            flood.fill(world, index(width - 1, y, z), fluid, false);
            flood.fill(world, index(0, y, z), fluid, false);
        }
    }
    borders(world);
}

// Level.setData replaces the two lowest layers and the top, but only the
// perimeter in between. Edge liquids use flowing IDs, unlike the interior.
fn borders(world: &mut World) {
    let (width, depth, height) = (
        world.width as usize,
        world.depth as usize,
        world.height as usize,
    );
    let area = width * depth;
    let surface = if world.ground_level > world.water_level && world.default_fluid == 8 {
        2
    } else {
        3
    };
    for y in 0..height {
        let tile = if (y as i32) < world.ground_level - 1 {
            7
        } else if (y as i32) < world.ground_level {
            surface
        } else if (y as i32) < world.water_level {
            world.default_fluid
        } else {
            0
        };
        let base = y * area;
        if y < 2 && tile == 7 {
            for i in base..base + area {
                world.blocks[i] = if world.blocks[i + area] == 0 { 11 } else { 7 };
            }
        } else if y < 2 || y == height - 1 {
            world.blocks[base..base + area].fill(tile);
        } else {
            world.blocks[base..base + width].fill(tile);
            world.blocks[base + area - width..base + area].fill(tile);
            for z in 1..depth - 1 {
                world.blocks[base + z * width] = tile;
                world.blocks[base + (z + 1) * width - 1] = tile;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::ivec3;

    #[test]
    fn rejects_open_pools_without_leaving_a_partial_fill() {
        let mut world = World::new(16, 16, 16);
        world.blocks.fill(1);
        let start = world.index(ivec3(7, 8, 7));
        world.blocks[start] = 0;
        let below = world.index(ivec3(7, 7, 7));
        world.blocks[below..below + 9].fill(0);
        let above = world.index(ivec3(7, 9, 7));
        world.blocks[above] = 0;
        let mut flood = Flood::default();
        flood.fill(&mut world, start, 9, true);
        assert_eq!(world.blocks[start], 0);
        world.blocks[below + 8] = 1;
        flood.fill(&mut world, start, 9, true);
        assert_eq!(world.blocks[start], 9);
        assert_eq!(world.blocks[below + 7], 9);
        assert_eq!(world.blocks[above], 0);
    }

    #[test]
    fn lake_volume_limit_is_exclusive() {
        let mut world = World::new(16, 16, 16);
        world.blocks.fill(1);
        for y in 2..10 {
            for z in 2..10 {
                let i = world.index(ivec3(2, y, z));
                world.blocks[i..i + 10].fill(0);
            }
        }
        let start = world.index(ivec3(2, 9, 2));
        let mut flood = Flood::default();
        flood.fill(&mut world, start, 11, true);
        assert!(!world.blocks.contains(&11));
        world.blocks[start + 1] = 1;
        flood.fill(&mut world, start, 11, true);
        assert_eq!(world.blocks.iter().filter(|&&id| id == 11).count(), 639);
    }
}
