mod fluids;
mod noise;
mod population;
mod terrain;

use crate::World;
use noise::Random;

pub use population::tree;

const ISLAND: u8 = 1;
const FLOATING: u8 = 2;
const FLAT: u8 = 3;
const HELL: u8 = 1;
const PARADISE: u8 = 2;
const WOODS: u8 = 3;

#[derive(Clone, Copy, Debug)]
pub struct GenOptions {
    pub kind: u8,
    pub shape: u8,
    pub size: u8,
    pub theme: u8,
    pub survival: bool,
    pub seed: u64,
}

impl Default for GenOptions {
    fn default() -> Self {
        Self {
            kind: ISLAND,
            shape: 0,
            size: 1,
            theme: 0,
            survival: true,
            seed: crate::unix_time().as_nanos() as u64,
        }
    }
}

impl GenOptions {
    fn dimensions(self) -> (i32, i32, i32) {
        let side = 128 << self.size.min(2);
        match self.shape {
            1 => (side / 2, 64, side * 2),
            2 => (side / 2, 256, side / 2),
            _ => (side, 64, side),
        }
    }

    fn environment(self, world: &mut World) {
        let clouds = if self.kind == FLOATING {
            -16
        } else {
            world.height + 2
        };
        let (sky, fog, cloud, brightness, elevation) = match self.theme {
            HELL => (0x100400, 0x100400, 0x210800, 7, world.height + 2),
            PARADISE => (0xc6deff, 0xc6deff, 0xeeeeff, 16, world.height + 64),
            WOODS => (0x757d87, 0x4d5a5b, 0x4d5a5b, 12, clouds),
            _ => (0x99ccff, 0xffffff, 0xffffff, 15, clouds),
        };
        world.sky_color = sky;
        world.fog_color = fog;
        world.cloud_color = cloud;
        world.sky_brightness = brightness;
        world.cloud_height = elevation;
        world.default_fluid = if self.theme == HELL { 10 } else { 8 };
    }
}

// The browser yields between stages; the native level worker runs them consecutively.
pub struct Generator {
    opts: GenOptions,
    world: World,
    random: Random,
    stage: u8,
}

impl Generator {
    pub fn new(opts: GenOptions, author: &str) -> Self {
        let (width, height, depth) = opts.dimensions();
        let mut world = World::new(width, height, depth);
        opts.environment(&mut world);
        world.survival = opts.survival;
        world.seed(opts.seed);
        world.author = author.into();
        Self {
            opts,
            world,
            random: Random::new(opts.seed),
            stage: 0,
        }
    }

    pub fn advance(&mut self) -> bool {
        let w = &mut self.world;
        match self.stage {
            0 => terrain::raise(w, self.opts, &mut self.random),
            1 => terrain::carve(w, &mut self.random),
            2 => fluids::fill(w, self.opts, &mut self.random),
            3 => population::populate(w, self.opts, &mut self.random),
            4 => w.relight(),
            5 if self.opts.survival => {
                for _ in 0..1000 {
                    w.spawn_mobs(&[]);
                }
            }
            _ => return false,
        }
        self.stage += 1;
        true
    }

    pub fn finish(mut self) -> World {
        while self.advance() {}
        self.world.created = crate::unix_time().as_millis() as i64;
        self.world
    }
}

pub fn generate(opts: GenOptions, author: &str) -> World {
    Generator::new(opts, author).finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{ivec3, IVec3};

    #[test]
    fn starter_house_has_a_walkable_exit_and_attached_torches() {
        let w = generate(
            GenOptions {
                kind: FLAT,
                shape: 1,
                size: 0,
                theme: 0,
                seed: 1,
                survival: false,
            },
            "test",
        );
        assert_eq!((w.width, w.height, w.depth), (64, 64, 256));
        let p = w.spawn;
        assert_eq!(w.get(p - IVec3::Y), 1);
        assert_eq!(w.get(p + IVec3::Y * 3), 5);
        for z in -5..=0 {
            let at = p + IVec3::Z * z;
            assert_eq!(w.get(at), 0);
            assert_eq!(w.get(at + IVec3::Y), 0);
            assert!(crate::item::opaque(w.get(at - IVec3::Y)));
        }
        for (x, face) in [(-2, 1), (2, 2)] {
            let torch = p + ivec3(x, 1, 0);
            assert_eq!((w.get(torch), w.meta(torch)), (50, face));
            assert_eq!(w.get(torch + IVec3::X * x.signum()), 5);
        }
        assert!(w.entities.is_empty());
    }

    #[test]
    fn deep_floating_hell_has_an_open_void_and_no_ocean() {
        let w = generate(
            GenOptions {
                kind: FLOATING,
                shape: 2,
                size: 0,
                theme: HELL,
                seed: 0,
                survival: false,
            },
            "test",
        );
        assert_eq!((w.width, w.height, w.depth), (64, 256, 64));
        assert_eq!(
            (w.ground_level, w.water_level, w.cloud_height),
            (-128, -16, 258)
        );
        assert_eq!(w.default_fluid, 10);
        assert!(w.blocks[..64 * 64 * 2].iter().all(|&id| id == 0));
        assert!(!w.blocks.iter().any(|id| matches!(id, 8 | 9)));
        assert_eq!(w.get(w.spawn - IVec3::Y), 1);
    }

    #[test]
    fn blocked_sapling_can_grow_after_obstruction_removed() {
        let mut w = World::new(16, 16, 16);
        let p = ivec3(8, 2, 8);
        w.set(p - IVec3::Y, 2, 0);
        w.set(p, 6, 15);
        w.set(p + IVec3::Y, 1, 0);
        assert!(!tree(&mut w, p, 42));
        assert_eq!((w.get(p), w.meta(p), w.get(p - IVec3::Y)), (6, 15, 2));
        w.set(p + IVec3::Y, 0, 0);
        assert!(tree(&mut w, p, 42));
        assert_eq!(w.get(p - IVec3::Y), 3);
        assert_eq!((w.get(p), w.meta(p)), (17, 0));
        let height = (0..=6).find(|&dy| w.get(p + IVec3::Y * dy) != 17).unwrap();
        assert!((4..=6).contains(&height));
        assert_eq!(w.get(p + ivec3(1, height, 0)), 18);
        assert_eq!(w.get(p + ivec3(1, height, 1)), 0);
    }
}
