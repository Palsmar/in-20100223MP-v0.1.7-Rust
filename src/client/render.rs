use crate::{media::Media, ui::Options};
use indev::{item, Entity, Event, Hit, Player, Stack, World};
use macroquad::prelude::*;
use std::f32::consts::{PI, TAU};

#[path = "render/actors.rs"]
mod actors;
#[path = "render/animation.rs"]
mod animation;
#[path = "render/effects.rs"]
mod effects;
#[path = "render/geometry.rs"]
mod geometry;
#[path = "render/gpu.rs"]
pub(super) mod gpu;
#[path = "render/terrain.rs"]
mod terrain;
pub(crate) use actors::avatar_item;
pub use geometry::Programs;
use geometry::*;

fn texture(bytes: &[u8]) -> Texture2D {
    let t = Texture2D::from_file_with_format(bytes, Some(ImageFormat::Png));
    t.set_filter(FilterMode::Nearest);
    t
}
fn image(bytes: &[u8]) -> Image {
    Image::from_file_with_format(bytes, Some(ImageFormat::Png)).expect("original PNG")
}

struct Textures {
    terrain: Texture2D,
    items: Texture2D,
    particles: Texture2D,
    skin: Texture2D,
    water: Texture2D,
    lava: Texture2D,
    clouds: Texture2D,
    sun: Texture2D,
    moon: Texture2D,
    grass: Texture2D,
    dirt: Texture2D,
    shadow: Texture2D,
    art: Texture2D,
    arrows: Texture2D,
    armor: [[Texture2D; 2]; 5],
    creeper: Texture2D,
    zombie: Texture2D,
    skeleton: Texture2D,
    spider: Texture2D,
    eyes: Texture2D,
    pig: Texture2D,
    sheep: Texture2D,
    fur: Texture2D,
    font: Texture2D,
    widths: [u8; 256],
}
impl Textures {
    fn new() -> Self {
        let glyphs = image(asset!("default.png"));
        let widths = std::array::from_fn(|i| {
            if i == 32 {
                return 4;
            }
            let start = (i / 16) * 8 * 128 + (i % 16) * 8;
            (0..8)
                .rev()
                .find(|&x| (0..8).any(|y| glyphs.bytes[(start + x + y * 128) * 4 + 3] > 0))
                .map_or(4, |x| x as u8 + 2)
        });
        let font = Texture2D::from_image(&glyphs);
        font.set_filter(FilterMode::Nearest);
        Self {
            terrain: texture(asset!("terrain.png")),
            items: texture(asset!("gui/items.png")),
            particles: texture(asset!("particles.png")),
            skin: texture(asset!("char.png")),
            water: texture(asset!("water.png")),
            lava: texture(asset!("water.png")),
            clouds: texture(asset!("clouds.png")),
            sun: texture(asset!("terrain/sun.png")),
            moon: texture(asset!("terrain/moon.png")),
            grass: texture(asset!("grass.png")),
            dirt: texture(asset!("dirt.png")),
            shadow: texture(asset!("shadow.png")),
            art: texture(asset!("art/kz.png")),
            arrows: texture(asset!("item/arrows.png")),
            armor: [
                [
                    texture(asset!("armor/cloth_1.png")),
                    texture(asset!("armor/cloth_2.png")),
                ],
                [
                    texture(asset!("armor/chain_1.png")),
                    texture(asset!("armor/chain_2.png")),
                ],
                [
                    texture(asset!("armor/iron_1.png")),
                    texture(asset!("armor/iron_2.png")),
                ],
                [
                    texture(asset!("armor/diamond_1.png")),
                    texture(asset!("armor/diamond_2.png")),
                ],
                [
                    texture(asset!("armor/gold_1.png")),
                    texture(asset!("armor/gold_2.png")),
                ],
            ],
            creeper: texture(asset!("mob/creeper.png")),
            zombie: texture(asset!("mob/zombie.png")),
            skeleton: texture(asset!("mob/skeleton.png")),
            spider: texture(asset!("mob/spider.png")),
            eyes: texture(asset!("mob/spider_eyes.png")),
            pig: texture(asset!("mob/pig.png")),
            sheep: texture(asset!("mob/sheep.png")),
            fur: texture(asset!("mob/sheep_fur.png")),
            font,
            widths,
        }
    }
}

// java.util.Random's 24-bit nextFloat, also used to place the 500 fixed stars.
struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x5deece66d)
    }
    fn float(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(0x5deece66d).wrapping_add(11) & ((1 << 48) - 1);
        (self.0 >> 24) as f32 / 16777216.
    }
    fn point(&mut self) -> Vec3 {
        vec3(self.float(), self.float(), self.float())
    }
}
fn rgb(c: u32) -> Vec3 {
    vec3(
        ((c >> 16) & 255) as f32,
        ((c >> 8) & 255) as f32,
        (c & 255) as f32,
    ) / 255.
}
fn tint(c: Vec3) -> Color {
    Color::new(c.x, c.y, c.z, 1.)
}
fn translate(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(vec3(x, y, z))
}
fn rx(a: f32) -> Mat4 {
    Mat4::from_rotation_x(a.to_radians())
}
fn ry(a: f32) -> Mat4 {
    Mat4::from_rotation_y(a.to_radians())
}
fn rz(a: f32) -> Mat4 {
    Mat4::from_rotation_z(a.to_radians())
}
fn scale(f: f32) -> Mat4 {
    Mat4::from_scale(Vec3::splat(f))
}

// Snapshot each simulation step, including catch-up ticks between frames.
#[derive(Default)]
struct Bob {
    previous: Vec3,
    current: Vec3,
}

impl Bob {
    fn tick(&mut self, p: &Player) {
        self.previous = self.current;
        let (amount, tilt) = if p.on_ground {
            (p.vel.x.hypot(p.vel.z).min(0.1), 0.)
        } else {
            (0., (-p.vel.y * 0.2).atan() * 15.)
        };
        self.current.x = p.walk;
        self.current.y += (amount - self.current.y) * 0.4;
        self.current.z += (tilt - self.current.z) * 0.8;
    }

    fn transform(&self, alpha: f32) -> Mat4 {
        let motion = self.previous.lerp(self.current, alpha);
        let phase = motion.x * PI;
        let amount = motion.y;
        translate(phase.sin() * amount * 0.5, -phase.cos().abs() * amount, 0.)
            * rz(phase.sin() * amount * 3.)
            * rx((phase + 0.2).cos().abs() * amount * 5. + motion.z)
    }
}

fn sky_levels(angle: f32) -> (f32, f32) {
    let sun = angle.cos();
    let day = (sun * 2. + 0.5).clamp(0., 1.);
    // Fade stars in between sunset and the end of twilight.
    let stars = (-4. * sun).clamp(0., 1.).powi(2) * 0.5;
    (day, stars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_only_fade_in_after_sunset() {
        for angle in [-1.4, -0.8, 0., 0.8, 1.4] {
            assert_eq!(sky_levels(angle).1, 0.);
        }
        let dusk = sky_levels(1.7).1;
        assert!(dusk > 0. && dusk < sky_levels(PI).1);
    }

    #[test]
    fn bob_is_continuous_when_starting_jumping_and_landing() {
        let mut player = Player::new("Walker", &World::new(16, 16, 16));
        let mut bob = Bob::default();
        let mut end = Mat4::IDENTITY;
        for (grounded, vy) in [(true, 0.), (false, 0.35), (false, -0.4), (true, 0.)] {
            player.on_ground = grounded;
            player.vel = vec3(0., vy, 0.12);
            player.walk += 0.12;
            bob.tick(&player);
            assert!(bob.transform(0.).abs_diff_eq(end, 0.00001));
            let mid = bob.transform(0.5);
            assert!(!mid.abs_diff_eq(end, 0.00001));
            end = bob.transform(1.);
            assert!(!mid.abs_diff_eq(end, 0.00001));
            assert!(end.w_axis.truncate().length() < 0.1);
        }
    }
}

struct Scene {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    view: Mat4,
    projection: Mat4,
    bob: Mat4,
    frustum: Frustum,
    fog: Vec4,
    sky: Color,
    cloud: Color,
    angle: f32,
    stars: f32,
    water: bool,
    alpha: f32,
    time: f32,
}
impl Scene {
    fn new(
        w: &World,
        p: &Player,
        o: &Options,
        alpha: f32,
        fog_light: f32,
        death: f32,
        motion: &Bob,
    ) -> Self {
        let mut eye = p.eye() + (p.prev_pos - p.pos) * (1. - alpha);
        let look = p.look();
        let medium = w.get(eye.floor().as_ivec3());
        let water = matches!(medium, 8 | 9);
        let mut back = 0.1;
        if o.third_person {
            back = 4.;
            for i in 0..8 {
                let offset = vec3((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32)
                    * 0.2
                    - Vec3::splat(0.1);
                if let Some(hit) = w.raycast(eye + offset, -look, back) {
                    back = hit.distance.max(0.);
                }
            }
        }
        eye -= look * back;
        let far = (1024 >> o.distance.min(3)) as f32;
        let mut fov: f32 = if water { 60. } else { 70. };
        let mut bob = Mat4::IDENTITY;
        if p.health <= 0 {
            fov /= (1. - 500. / (death + 500.)) * 2. + 1.;
            bob *= rz(40. - 8000. / (death + 200.));
        }
        if p.hurt_time > 0 {
            let f = ((p.hurt_time as f32 - alpha) / 10.).clamp(0., 1.);
            bob *= rz(-14. * (f.powi(4) * PI).sin());
        }
        if o.bob_view && !o.third_person && p.health > 0 {
            bob *= motion.transform(alpha);
        }
        let projection = Mat4::perspective_rh_gl(
            fov.to_radians(),
            screen_width() / screen_height(),
            0.05,
            far,
        );
        let orientation = rx(p.pitch) * ry(p.yaw + 180.);
        let right = orientation.transpose().transform_vector3(Vec3::X);
        let up = orientation.transpose().transform_vector3(Vec3::Y);
        let view = bob * orientation * Mat4::from_translation(-eye);
        let frustum = Frustum::new(projection * view);
        let angle = if w.sky_brightness > 15 {
            0.
        } else {
            ((w.time as f32 + alpha) / 24000. - 0.15) * TAU
        };
        let (day, stars) = sky_levels(angle);
        let sky = rgb(w.sky_color) * day;
        let cloud = rgb(w.cloud_color) * vec3(0.9 * day + 0.1, 0.9 * day + 0.1, 0.85 * day + 0.15);
        let atmosphere =
            rgb(w.fog_color) * vec3(0.94 * day + 0.06, 0.94 * day + 0.06, 0.91 * day + 0.09);
        let mix = 1. - (1. / (4. - o.distance as f32)).powf(0.25);
        let (fog, density) = match medium {
            8 | 9 => (vec3(0.02, 0.02, 0.2), -0.1),
            10 | 11 => (vec3(0.6, 0.1, 0.), -2.),
            _ => (atmosphere.lerp(sky, mix), far),
        };
        Self {
            eye,
            right,
            up,
            projection,
            view,
            frustum,
            bob,
            fog: (fog * fog_light).extend(density),
            angle,
            stars,
            sky: tint(sky),
            cloud: tint(cloud),
            water,
            alpha,
            time: (w.ticks % 2_048_000) as f32 + alpha,
        }
    }
}

pub struct Renderer {
    textures: Textures,
    terrain: terrain::Terrain,
    animation: animation::Animation,
    effects: effects::Effects,
    batch: Batch,
    stars: Vec<[Vec3; 4]>,
    ticks: Option<u64>,
    death: u32,
    fog_light: f32,
    actors: actors::Actors,
    bob: Bob,
    stereo: Option<RenderTarget>,
}

impl Renderer {
    pub fn new(player: &Player) -> Self {
        let mut rng = Rng::new(10842);
        let mut rot = Quat::IDENTITY;
        let stars = (0..500)
            .map(|_| {
                rot *= Quat::from_euler(
                    EulerRot::XYZ,
                    TAU * rng.float(),
                    TAU * rng.float(),
                    TAU * rng.float(),
                );
                let size = 0.25 + rng.float() * 0.25;
                plane(
                    rot * Vec3::NEG_Y * 100.,
                    rot * Vec3::X * size,
                    rot * Vec3::Z * size,
                )
            })
            .collect();
        Self {
            textures: Textures::new(),
            terrain: terrain::Terrain::default(),
            animation: animation::Animation::new(),
            effects: effects::Effects::new(),
            batch: Batch::default(),
            stars,
            ticks: None,
            death: 0,
            fog_light: 1.,
            actors: actors::Actors::new(player),
            bob: Bob::default(),
            stereo: None,
        }
    }
    pub fn tick_motion(&mut self, w: &World, p: &Player) {
        self.actors.tick(w, p);
        self.bob.tick(p);
    }
    pub fn event(&mut self, event: &Event) {
        self.effects.event(event);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        prog: &Programs,
        w: &mut World,
        p: &Player,
        media: &mut Media,
        hit: Option<Hit>,
        o: &Options,
        alpha: f32,
    ) {
        let prev = self.ticks.replace(w.ticks);
        let steps = prev.map_or(1, |t| w.ticks.saturating_sub(t).min(20)) as usize;
        if steps > 0 {
            self.death = if p.health <= 0 {
                self.death + steps as u32
            } else {
                0
            };
            let blend = o.distance as f32 / 3.;
            let light = 1. + (w.brightness(p.eye().floor().as_ivec3()) - 1.) * blend;
            self.fog_light += (light - self.fog_light) * (1. - 0.9f32.powi(steps as i32));
            self.animation
                .animate(&self.textures, if prev.is_none() { 32 } else { steps });
        }
        let scene = Scene::new(
            w,
            p,
            o,
            alpha,
            self.fog_light,
            self.death as f32 + alpha,
            &self.bob,
        );
        self.terrain.prepare(w, &scene, o.anaglyph);
        for _ in 0..steps {
            self.effects.tick(w, p, hit, &self.terrain);
        }
        if o.anaglyph {
            let (width, height) = (screen_width() as u32, screen_height() as u32);
            if self
                .stereo
                .as_ref()
                .map(|t| (t.texture.width() as u32, t.texture.height() as u32))
                != Some((width, height))
            {
                self.stereo = Some(render_target_ex(
                    width,
                    height,
                    RenderTargetParams {
                        sample_count: 1,
                        depth: true,
                    },
                ));
            }
            self.pass(prog, w, p, media, hit, o, &scene, -1.);
            self.pass(prog, w, p, media, hit, o, &scene, 1.);
            set_default_camera();
            let m = &prog.additive;
            m.set_uniform("Scene", vec4(15., 0., 0., 0.));
            gl_use_material(m);
            draw_texture_ex(
                &self.stereo.as_ref().unwrap().texture,
                0.,
                0.,
                WHITE,
                DrawTextureParams {
                    flip_y: true,
                    ..Default::default()
                },
            );
        } else {
            self.stereo = None;
            self.pass(prog, w, p, media, hit, o, &scene, 0.);
        }
        gl_use_default_material();
        set_default_camera();
    }
    #[allow(clippy::too_many_arguments)]
    fn pass(
        &mut self,
        prog: &Programs,
        w: &World,
        p: &Player,
        media: &mut Media,
        hit: Option<Hit>,
        o: &Options,
        s: &Scene,
        eye: f32,
    ) {
        let target = if eye > 0. {
            self.stereo.as_ref().map(|t| t.render_pass.clone())
        } else {
            None
        };
        let projection =
            translate(eye * 0.07, 0., 0.) * s.projection * translate(-eye * 0.1, 0., 0.);
        let view = projection * s.view;
        set_camera(&View(view, target.clone()));
        let f = s.fog.truncate();
        clear_background(tint(if eye < 0. {
            vec3(f.dot(vec3(0.3, 0.59, 0.11)), 0., 0.)
        } else if eye > 0. {
            vec3(0., 0.3 * f.x + 0.7 * f.y, 0.3 * f.x + 0.7 * f.z)
        } else {
            f
        }));
        let t = &self.textures;
        let b = &mut self.batch;
        let scene = vec4(w.sky_light() as f32, eye, 0., 0.);
        prog.configure(s.fog, scene);
        sky(w, b, &self.stars, t, prog, s);
        let terrain = gpu::TerrainView::new(&self.terrain, &t.terrain, view, s.fog, scene);
        terrain.draw_land(&prog.terrain);
        gl_use_material(&prog.objects);
        let block = s.eye.floor().as_ivec3();
        let id = w.get(block);
        if item::opaque(id) {
            let lo = block.as_vec3();
            for side in 0..6 {
                b.quad(
                    face(lo, lo + Vec3::ONE, side),
                    FULL,
                    grey(0.25),
                    tile(item::texture(id, side as u8, w.meta(block)), 0xf0),
                );
            }
            b.flush(Some(&t.terrain));
        }
        self.actors.draw(w, p, media, b, t, s, o);
        self.effects.draw(w, p, b, t, s);
        let ground = if w.ground_level > w.water_level && matches!(w.default_fluid, 8 | 9) {
            &t.grass
        } else {
            &t.dirt
        };
        boundary(b, w, w.ground_level, ground, false);
        if let Some(h) = hit.filter(|_| s.water) {
            terrain::selection(b, w, h, p.mining, s.eye, prog, &t.terrain);
        }
        boundary(
            b,
            w,
            w.water_level,
            if matches!(w.default_fluid, 10 | 11) {
                &t.lava
            } else {
                &t.water
            },
            true,
        );
        terrain.draw_water(&prog.terrain);
        if let Some(h) = hit.filter(|_| !s.water) {
            terrain::selection(b, w, h, p.mining, s.eye, prog, &t.terrain);
        }
        if !o.third_person {
            set_camera(&View(projection * s.bob, target.clone()));
            prog.objects.set_uniform("Scene", vec4(15., eye, 1., 0.));
            prog.objects.set_uniform("Fog", Vec4::ZERO);
            gl_use_material(&prog.objects);
            self.actors.draw_hand(w, p, media, b, t, s);
            if p.fire > 0 || s.water {
                set_camera(&View(projection, target));
                gl_use_material(&prog.overlay);
                if p.fire > 0 {
                    for i in 0..2 {
                        let side = (i * 2 - 1) as f32;
                        let m = translate(-side * 0.24, -0.3, 0.) * ry(side * 10.);
                        let q = plane(Vec3::NEG_Z * 0.5, -Vec3::X * 0.5, Vec3::Y * 0.5);
                        b.quad(
                            q.map(|v| m.transform_point3(v)),
                            FULL,
                            Color::new(1., 1., 1., 0.9),
                            tile(31 + 16 * i as u8, 0xf0),
                        );
                    }
                    b.flush(Some(&t.terrain));
                }
                if s.water {
                    let u = -p.yaw / 64.;
                    let v = p.pitch / 64.;
                    let l = w.brightness(p.eye().floor().as_ivec3());
                    b.quad(
                        plane(Vec3::NEG_Z * 0.5, -Vec3::X, Vec3::Y),
                        vec4(u, v, u + 4., v + 4.),
                        Color::new(l, l, l, 0.5),
                        WHITE_LIGHT,
                    );
                    b.flush(Some(&t.water));
                }
            }
        }
    }
}

fn sky(w: &World, b: &mut Batch, stars: &[[Vec3; 4]], t: &Textures, prog: &Programs, s: &Scene) {
    gl_use_material(&prog.sky);
    let mid = vec3(s.eye.x, w.height as f32 + 10., s.eye.z);
    b.quad(
        plane(mid, Vec3::X * 2048., Vec3::Z * 2048.),
        FULL,
        s.sky,
        WHITE_LIGHT,
    );
    b.flush(None);
    gl_use_material(&prog.additive);
    let rot = Quat::from_rotation_x(s.angle);
    for (sign, size, tex) in [(1., 30., &t.sun), (-1., 20., &t.moon)] {
        b.quad(
            plane(
                s.eye + rot * Vec3::Y * (100. * sign),
                Vec3::X * (size * sign),
                rot * Vec3::NEG_Z * size,
            ),
            FULL,
            WHITE,
            WHITE_LIGHT,
        );
        b.flush(Some(tex));
    }
    if s.stars > 0. {
        for quad in stars {
            b.quad(
                quad.map(|v| s.eye + rot * v),
                FULL,
                grey(s.stars),
                WHITE_LIGHT,
            );
        }
        b.flush(None);
    }
    gl_use_material(&prog.objects);
    let u = (s.eye.x + s.time * 0.03) / 2048.;
    let v = s.eye.z / 2048.;
    let center = vec3(s.eye.x, w.cloud_height as f32, s.eye.z);
    b.quad(
        plane(center, Vec3::X * 2048., Vec3::NEG_Z * 2048.),
        vec4(u - 1., v - 1., u + 1., v + 1.),
        s.cloud,
        WHITE_LIGHT,
    );
    b.flush(Some(&t.clouds));
}

fn boundary(b: &mut Batch, w: &World, level: i32, tex: &Texture2D, fluid: bool) {
    let (x, z) = (w.width as f32, w.depth as f32);
    let off = if fluid {
        vec3(0.01, -0.09, 0.01)
    } else {
        Vec3::ZERO
    };
    let color = grey(if fluid && matches!(w.default_fluid, 10 | 11) {
        1.
    } else {
        w.brightness(ivec3(0, level, 0))
    });
    let mut slab = |a: f32, c: f32, d: f32, e: f32| {
        let lo = vec3(a, level as f32, c) + off;
        let hi = vec3(d, level as f32, e) + off;
        b.quad(
            face(lo, hi, 1),
            vec4(0., 0., d - a, e - c),
            color,
            WHITE_LIGHT,
        );
    };
    if level < 0 {
        slab(-2048., -2048., x + 2048., z + 2048.);
    } else {
        slab(-2048., -2048., 0., z + 2048.);
        slab(x, -2048., x + 2048., z + 2048.);
        slab(0., -2048., x, 0.);
        slab(0., z, x, z + 2048.);
    }
    b.flush(Some(tex));
}
