// java.util.Random, including the rejection step for non-power-of-two bounds.
pub(super) struct Random(u64);

impl Random {
    const MULTIPLIER: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;

    pub(super) fn new(seed: u64) -> Self {
        Self((seed ^ Self::MULTIPLIER) & Self::MASK)
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.0 = self.0.wrapping_mul(Self::MULTIPLIER).wrapping_add(11) & Self::MASK;
        (self.0 >> (48 - bits)) as i32
    }

    pub(super) fn int(&mut self, bound: i32) -> i32 {
        if bound & (bound - 1) == 0 {
            return ((self.next(31) as i64 * bound as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let value = bits % bound;
            if (bits - value).checked_add(bound - 1).is_some() {
                return value;
            }
        }
    }

    pub(super) fn float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }
}

struct Perlin([u8; 512]);

impl Perlin {
    fn new(random: &mut Random) -> Self {
        let mut p = [0; 512];
        for (i, entry) in p[..256].iter_mut().enumerate() {
            *entry = i as u8;
        }
        for i in 0..256 {
            p.swap(i, i + random.int((256 - i) as i32) as usize);
            p[i + 256] = p[i];
        }
        Self(p)
    }

    // The original uses the zero plane of 3D noise. The last interpolation
    // weight is zero, but the third permutation lookup still matters.
    fn at(&self, x: f64, z: f64) -> f64 {
        fn fade(t: f64) -> f64 {
            t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
        }
        fn lerp(t: f64, a: f64, b: f64) -> f64 {
            a + t * (b - a)
        }
        let p = &self.0;
        let xi = (x.floor() as i32 & 255) as usize;
        let zi = (z.floor() as i32 & 255) as usize;
        let x = x - x.floor();
        let z = z - z.floor();
        let a = p[xi] as usize + zi;
        let b = p[xi + 1] as usize + zi;
        let gradient = |index: usize, x: f64, z: f64| {
            let hash = p[p[index] as usize] & 15;
            let u = if hash < 8 { x } else { z };
            let v = match hash {
                0..=3 => z,
                12 | 14 => x,
                _ => 0.0,
            };
            (if hash & 1 == 0 { u } else { -u }) + (if hash & 2 == 0 { v } else { -v })
        };
        let u = fade(x);
        lerp(
            fade(z),
            lerp(u, gradient(a, x, z), gradient(b, x - 1.0, z)),
            lerp(
                u,
                gradient(a + 1, x, z - 1.0),
                gradient(b + 1, x - 1.0, z - 1.0),
            ),
        )
    }
}

pub(super) struct Octaves<const N: usize>([Perlin; N]);

impl<const N: usize> Octaves<N> {
    pub(super) fn new(random: &mut Random) -> Self {
        Self(std::array::from_fn(|_| Perlin::new(random)))
    }

    pub(super) fn at(&self, x: f64, z: f64) -> f64 {
        let mut sum = 0.0;
        let mut scale = 1.0;
        for octave in &self.0 {
            sum += octave.at(x / scale, z / scale) * scale;
            scale *= 2.0;
        }
        sum
    }
}

pub(super) struct Distorted {
    source: Octaves<8>,
    offset: Octaves<8>,
}

impl Distorted {
    pub(super) fn new(random: &mut Random) -> Self {
        Self {
            source: Octaves::new(random),
            offset: Octaves::new(random),
        }
    }

    pub(super) fn at(&self, x: f64, z: f64) -> f64 {
        self.source.at(x + self.offset.at(x, z), z)
    }
}
