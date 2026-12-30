use super::*;

// Feedback fields from TextureWaterFX / TextureWaterFlowFX / TextureLavaFX.
struct Fluid {
    current: [f32; 256],
    next: [f32; 256],
    heat: [f32; 256],
    impulse: [f32; 256],
}
impl Fluid {
    fn new() -> Self {
        Self {
            current: [0.; 256],
            next: [0.; 256],
            heat: [0.; 256],
            impulse: [0.; 256],
        }
    }
    fn tick(&mut self, icon: u8, image: &mut Image, rng: &mut Rng) {
        let lava = icon == 30;
        let flow = icon == 46;
        let index = |x: i32, y: i32| ((x & 15) + 16 * (y & 15)) as usize;
        let drift = |v: i32| ((v as f32 * TAU / 16.).sin() * 1.2) as i32;
        for x in 0..16 {
            for y in 0..16 {
                let i = index(x, y);
                let mut sum = 0.;
                if lava {
                    let a = x + drift(y);
                    let b = y + drift(x);
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            sum += self.current[index(a + dx, b + dy)];
                        }
                    }
                    self.next[i] = sum * 0.1
                        + (self.heat[i]
                            + self.heat[index(x + 1, y)]
                            + self.heat[index(x + 1, y + 1)]
                            + self.heat[index(x, y + 1)])
                            * 0.2;
                } else {
                    for k in -1..=1 {
                        sum += self.current[if flow {
                            index(x, y + k - 1)
                        } else {
                            index(x + k, y)
                        }];
                    }
                    self.next[i] = sum / if flow { 3.2 } else { 3.3 } + self.heat[i] * 0.8;
                }
            }
        }
        std::mem::swap(&mut self.current, &mut self.next);
        let (rise, decay, chance, kick) = if lava {
            (0.01, 0.06, 0.005, 1.5)
        } else if flow {
            (0.05, 0.3, 0.2, 0.5)
        } else {
            (0.05, 0.1, 0.05, 0.5)
        };
        for (i, pixel) in image.bytes.chunks_exact_mut(4).enumerate() {
            self.heat[i] = (self.heat[i] + self.impulse[i] * rise).max(0.);
            self.impulse[i] -= decay;
            if rng.float() < chance {
                self.impulse[i] = kick;
            }
            let f = (self.current[i] * if lava { 2. } else { 1. }).min(1.);
            let s = f * f;
            pixel.copy_from_slice(&if lava {
                [
                    (155. + 100. * f) as u8,
                    (255. * s) as u8,
                    (128. * s * s) as u8,
                    255,
                ]
            } else {
                [
                    (32. + 32. * s) as u8,
                    (50. + 64. * s) as u8,
                    255,
                    (146. + 50. * s) as u8,
                ]
            });
        }
    }
}

struct Fire {
    current: [f32; 320],
    next: [f32; 320],
}
impl Fire {
    fn new() -> Self {
        Self {
            current: [0.; 320],
            next: [0.; 320],
        }
    }

    fn tick(&mut self, image: &mut Image, rng: &mut Rng) {
        for x in 0..16usize {
            for y in 0..19 {
                let mut sum = self.current[x + (y + 1) * 16] * 18.;
                for i in x.saturating_sub(1)..=(x + 1).min(15) {
                    sum += self.current[i + y * 16] + self.current[i + (y + 1) * 16];
                }
                // The six neighbors include cold air outside the tile. Heat
                // must decay as it rises, or the whole sprite saturates white.
                self.next[x + y * 16] = sum / (24. * 1.06);
            }
            self.next[x + 304] =
                rng.float() * rng.float() * rng.float() * 4. + rng.float() * 0.1 + 0.2;
        }
        std::mem::swap(&mut self.current, &mut self.next);
        for (pixel, &heat) in image.bytes.chunks_exact_mut(4).zip(self.current.iter()) {
            let f = (heat * 1.8).min(1.);
            pixel.copy_from_slice(&[
                (100. + 155. * f) as u8,
                (255. * f * f) as u8,
                (f.powi(10) * 255.) as u8,
                if f < 0.5 { 0 } else { 255 },
            ]);
        }
    }
}

pub(super) struct Animation {
    fluids: [Fluid; 3],
    fire: [Fire; 2],
    gear: Image,
    hub: Image,
    buffer: Image,
    rotation: i32,
    rng: Rng,
}
impl Animation {
    pub fn new() -> Self {
        Self {
            fluids: std::array::from_fn(|_| Fluid::new()),
            fire: std::array::from_fn(|_| Fire::new()),
            gear: image(asset!("misc/gear.png")),
            hub: image(asset!("misc/gearmiddle.png")),
            rotation: 0,
            buffer: Image::gen_image_color(16, 16, BLACK),
            rng: Rng::new(1937),
        }
    }
    pub fn animate(&mut self, t: &Textures, steps: usize) {
        if steps == 0 {
            return;
        }
        let upload = |icon: u8, frame: &Image| {
            t.terrain.update_part(
                frame,
                (icon as i32 % 16) * 16,
                (icon as i32 / 16) * 16,
                16,
                16,
            )
        };
        for (fluid, icon) in self.fluids.iter_mut().zip([14, 46, 30]) {
            for _ in 0..steps {
                fluid.tick(icon, &mut self.buffer, &mut self.rng);
            }
            upload(icon, &self.buffer);
            if icon == 14 {
                t.water.update(&self.buffer);
            }
            if icon == 30 {
                t.lava.update(&self.buffer);
            }
        }
        for (fire, icon) in self.fire.iter_mut().zip([31, 47]) {
            for _ in 0..steps {
                fire.tick(&mut self.buffer, &mut self.rng);
            }
            upload(icon, &self.buffer);
        }
        self.rotation = (self.rotation + steps as i32) & 63;
        for i in 0..2 {
            let (s, c) = ((2 + self.rotation * (2 * i - 1)) as f32 * TAU / 64.).sin_cos();
            for (p, pixel) in self.buffer.bytes.chunks_exact_mut(4).enumerate() {
                let x = (p as f32 % 16. / 15. - 0.5) * 31.;
                let y = ((p / 16) as f32 / 15. - 0.5) * 31.;
                let u = (c * x - s * y + 16.) as i32;
                let v = (s * x + c * y + 16.) as i32;
                if self.hub.bytes[p * 4 + 3] > 128 {
                    pixel.copy_from_slice(&self.hub.bytes[p * 4..p * 4 + 4]);
                } else if (0..32).contains(&u) && (0..32).contains(&v) {
                    let j = ((v * 32 + u) * 4) as usize;
                    pixel.copy_from_slice(&self.gear.bytes[j..j + 4]);
                } else {
                    pixel.fill(0);
                }
            }
            upload(62 + i as u8, &self.buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_cools_to_transparent_tips_after_warmup() {
        let mut fire = Fire::new();
        let mut rng = Rng::new(1937);
        let mut image = Image::gen_image_color(16, 16, BLACK);
        for _ in 0..64 {
            fire.tick(&mut image, &mut rng);
        }
        let mut pixels = image.bytes.chunks_exact(4);
        assert!(pixels.clone().take(64).any(|p| p[3] == 0));
        assert!(pixels.clone().skip(192).any(|p| p[3] == 255));
        assert!(pixels.any(|p| p[3] == 255 && p[0] > p[1] && p[1] > p[2]));
    }
}
