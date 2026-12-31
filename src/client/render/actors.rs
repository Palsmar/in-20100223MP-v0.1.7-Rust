use super::*;
use std::collections::HashMap;
use terrain::cube;

fn diffuse(n: Vec3) -> f32 {
    let n = n.normalize_or_zero();
    let a = n.dot(vec3(0.189, 0.941, -0.282)).max(0.);
    let b = n.dot(vec3(-0.174, 0.871, 0.456)).max(0.);
    (0.4 + 0.6 * (a + b)).min(1.)
}
fn transformed(q: [Vec3; 4], matrix: Mat4) -> [Vec3; 4] {
    q.map(|v| matrix.transform_point3(v))
}

// ModelRenderer operates in pixel units with Y down and the nose at -Z.
// Skin boxes unfold as a strip of four walls and a pair of lids above it.
struct Model<'a> {
    b: &'a mut Batch,
    light: f32,
    hurt: bool,
}
impl Model<'_> {
    fn part(
        &mut self,
        mat: Mat4,
        uv: [i32; 2],
        origin: [i32; 3],
        dimensions: [i32; 3],
        grow: f32,
        mirror: bool,
    ) {
        let size = IVec3::from_array(dimensions).as_vec3();
        let mut lo = IVec3::from_array(origin).as_vec3() - Vec3::splat(grow);
        let mut hi = lo + size + Vec3::splat(2. * grow);
        if mirror {
            std::mem::swap(&mut lo.x, &mut hi.x);
        }
        let (x, y, z) = (hi.x, hi.y, hi.z);
        let (a, b, c) = (lo.x, lo.y, lo.z);
        let vertices = [
            lo,
            vec3(x, b, c),
            vec3(x, y, c),
            vec3(a, y, c),
            vec3(a, b, z),
            vec3(x, b, z),
            hi,
            vec3(a, y, z),
        ]
        .map(|v| mat.transform_point3(v));
        let [w, h, d] = dimensions;
        let [u, v] = uv;
        let faces = [
            ([1, 2, 6, 5], d + w, d, d, h),
            ([4, 7, 3, 0], 0, d, d, h),
            ([4, 0, 1, 5], d, 0, w, d),
            ([3, 7, 6, 2], d + w, 0, w, d),
            ([0, 3, 2, 1], d, d, w, h),
            ([5, 6, 7, 4], d + w + d, d, w, h),
        ];
        for (f, l, t, width, height) in faces {
            let q = f.map(|i| vertices[i]);
            let n = (q[1] - q[0]).cross(q[2] - q[0]);
            let br = self.light * diffuse(if mirror { -n } else { n });
            let light = if self.hurt { HURT_LIGHT } else { WHITE_LIGHT };
            let uv = vec4(
                (u + l) as f32 + 0.1,
                (v + t) as f32 + 0.1,
                (u + l + width) as f32 - 0.1,
                (v + t + height) as f32 - 0.1,
            ) / vec4(64., 32., 64., 32.);
            self.b.quad(q, uv, grey(br), light);
        }
    }
    fn humanoid(
        &mut self,
        t: &Textures,
        skin: &Texture2D,
        base: Mat4,
        pose: &Pose,
        armor: &[Stack; 4],
        held: Stack,
    ) {
        let head = base * pose.head();
        let swing = pose.swing;
        let twist = (swing.sqrt() * TAU).sin() * 0.2;
        let body = base * Mat4::from_rotation_y(twist);
        let attack = (swing * PI).sin();
        let strike = ((1. - (1. - swing).powi(4)) * PI).sin();
        let thin = pose.kind == 51;
        let mut arms = [Mat4::IDENTITY; 2];
        let mut legs = arms;
        for i in 0..2 {
            let sign = if i == 0 { 1. } else { -1. };
            let idle = (pose.age * 0.067).sin() * 0.05 * sign;
            let roll = ((pose.age * 0.09).cos() * 0.05 + 0.05) * sign;
            let (x, y, z) = if matches!(pose.kind, 51 | 53 | 54) {
                let a = ((1. - (1. - swing).powi(2)) * PI).sin();
                (
                    -PI * 0.5 - attack * 1.2 + a * 0.4 + idle,
                    sign * (attack * 0.6 - 0.1),
                    roll,
                )
            } else {
                let x = -pose.step() * 2. * sign + idle;
                let z = ((pose.limb * if i == 0 { 0.2312 } else { 0.2812 }).cos() + sign)
                    * pose.speed
                    + roll;
                if i == 0 {
                    (
                        x - strike * 1.2 - attack * (pose.pitch.to_radians() - 0.7) * 0.75,
                        twist * 3.,
                        z - attack * 0.4,
                    )
                } else {
                    (x + twist, twist, z)
                }
            };
            let pivot = body.transform_point3(vec3(-sign * 5., 2., 0.));
            arms[i] = Mat4::from_translation(pivot)
                * Mat4::from_cols(base.x_axis, base.y_axis, base.z_axis, Vec4::W)
                * Mat4::from_euler(EulerRot::ZYX, z, y, x);
            legs[i] = base
                * translate(-sign * 2., 12., 0.)
                * Mat4::from_rotation_x(pose.step() * 1.4 * sign);
        }
        for layer in 0..=4 {
            let tex = if layer == 0 {
                skin
            } else {
                let id = armor[layer - 1].id;
                if !(298..=317).contains(&id) {
                    continue;
                }
                &t.armor[((id - 298) / 4) as usize][usize::from(layer == 3)]
            };
            let size = match layer {
                0 => 0.,
                3 => 0.5,
                _ => 1.,
            };
            if layer <= 1 {
                self.part(head, [0, 0], [-4, -8, -4], [8, 8, 8], size, false);
                if layer == 0 && pose.kind == 0 {
                    self.part(head, [32, 0], [-4, -8, -4], [8, 8, 8], 0.5, false);
                }
            }
            if matches!(layer, 0 | 2 | 3) {
                self.part(body, [16, 16], [-4, 0, -2], [8, 12, 4], size, false);
            }
            for i in 0..2 {
                if matches!(layer, 0 | 2) {
                    let origin = if thin {
                        [-1, -2, -1]
                    } else if i == 0 {
                        [-3, -2, -2]
                    } else {
                        [-1, -2, -2]
                    };
                    self.part(
                        arms[i],
                        [40, 16],
                        origin,
                        if thin { [2, 12, 2] } else { [4, 12, 4] },
                        size,
                        i == 1,
                    );
                }
                if matches!(layer, 0 | 3 | 4) {
                    self.part(
                        legs[i],
                        [0, 16],
                        if thin { [-1, 0, -1] } else { [-2, 0, -2] },
                        if thin { [2, 12, 2] } else { [4, 12, 4] },
                        size,
                        i == 1,
                    );
                }
            }
            self.b.flush(Some(tex));
        }
        if !held.empty() {
            let m = grip(arms[0], held.id);
            held_model(self.b, t, held, m, self.light, false);
        }
    }
    fn quad_mob(&mut self, base: Mat4, pose: &Pose, fur: bool) {
        let creep = pose.kind == 50;
        let sheep = pose.kind == 91;
        let head = if creep {
            translate(0., 4., 0.)
        } else if sheep {
            translate(0., 6., -8.)
        } else {
            translate(0., 12., -6.)
        };
        let head = base * head * pose.head();
        if creep {
            self.part(head, [0, 0], [-4, -8, -4], [8, 8, 8], 0., false);
            self.part(
                base * translate(0., 4., 0.),
                [16, 16],
                [-4, 0, -2],
                [8, 12, 4],
                0.,
                false,
            );
        } else if sheep {
            if fur {
                self.part(head, [0, 0], [-3, -4, -4], [6, 6, 6], 0.6, false);
            } else {
                self.part(head, [0, 0], [-3, -4, -6], [6, 6, 8], 0., false);
            }
            self.part(
                base * translate(0., 5., 2.) * rx(90.),
                [28, 8],
                [-4, -10, -7],
                [8, 16, 6],
                if fur { 1.75 } else { 0. },
                false,
            );
        } else {
            self.part(head, [0, 0], [-4, -4, -8], [8, 8, 8], 0., false);
            self.part(
                base * translate(0., 11., 2.) * rx(90.),
                [28, 8],
                [-5, -10, -7],
                [10, 16, 8],
                0.,
                false,
            );
        }
        for i in 0..4 {
            let side = if i % 2 == 0 { -1. } else { 1. };
            let end = if i < 2 { 1. } else { -1. };
            let offset = if creep {
                translate(side * 2., 16., end * 4.)
            } else {
                translate(side * 3., if sheep { 12. } else { 18. }, 1. + end * 6.)
            };
            let leg = base * offset * Mat4::from_rotation_x(-pose.step() * 1.4 * side * end);
            self.part(
                leg,
                [0, 16],
                [-2, 0, -2],
                [4, if sheep && !fur { 12 } else { 6 }, 4],
                if fur { 0.5 } else { 0. },
                false,
            );
        }
    }
    fn spider(&mut self, base: Mat4, pose: &Pose, eyes: bool) {
        self.part(
            base * translate(0., 15., -3.) * pose.head(),
            [32, 4],
            [-4, -4, -8],
            [8, 8, 8],
            0.,
            false,
        );
        if eyes {
            return;
        }
        self.part(
            base * translate(0., 15., 0.),
            [0, 0],
            [-3, -3, -3],
            [6, 6, 6],
            0.,
            false,
        );
        self.part(
            base * translate(0., 15., 9.),
            [0, 12],
            [-5, -4, -6],
            [10, 8, 12],
            0.,
            false,
        );
        for (i, p) in [0., PI, PI * 0.5, PI * 1.5].into_iter().enumerate() {
            let angle = pose.limb * 0.6662;
            let y = [2., 1., -1., -2.][i] * PI / 8. - (angle * 2. + p).cos() * 0.4 * pose.speed;
            let z = if i == 0 || i == 3 {
                PI / 4.
            } else {
                0.58119464
            } - (angle + p).sin().abs() * 0.4 * pose.speed;
            for side in [-1., 1.] {
                let leg = base
                    * translate(side * 4., 15., 2. - i as f32)
                    * Mat4::from_rotation_z(z * side)
                    * Mat4::from_rotation_y(-y * side);
                self.part(
                    leg,
                    [18, 0],
                    [if side < 0. { -15 } else { -1 }, -1, -1],
                    [16, 2, 2],
                    0.,
                    false,
                );
            }
        }
    }
}

struct Pose {
    kind: u8,
    body: f32,
    yaw: f32,
    pitch: f32,
    age: f32,
    swing: f32,
    limb: f32,
    speed: f32,
}
impl Pose {
    fn head(&self) -> Mat4 {
        // Model space reverses the Z axis, hence the opposite yaw sign.
        ry(self.yaw - self.body) * rx(self.pitch)
    }
    fn step(&self) -> f32 {
        (self.limb * 0.6662).cos() * self.speed
    }
}

fn turn(delta: f32) -> f32 {
    (delta + 180.).rem_euclid(360.) - 180.
}

#[derive(Clone, Copy)]
struct Frame {
    yaw: f32,
    pitch: f32,
    body: f32,
    speed: f32,
    swing: f32,
}

struct Motion {
    previous: Frame,
    current: Frame,
    distance: f32,
    rise: f32,
    curve: f32,
    tick: u64,
}

impl Motion {
    fn new(yaw: f32, pitch: f32) -> Self {
        let frame = Frame {
            yaw,
            pitch,
            body: yaw,
            speed: 0.,
            swing: 0.,
        };
        Self {
            previous: frame,
            current: frame,
            distance: 0.,
            rise: 0.,
            curve: 0.,
            tick: 0,
        }
    }

    fn advance(&mut self, delta: Vec3, yaw: f32, pitch: f32, grounded: bool, swing: f32) {
        self.previous = self.current;
        let frame = &mut self.current;
        // The simulation marks a fresh stroke with 0.01, then adds 1/8 per tick.
        frame.swing = (swing - 0.01).max(0.);
        let stride = delta.x.hypot(delta.z);
        frame.speed += ((stride * 4.).min(1.) - frame.speed) * 0.4;
        self.distance += frame.speed;
        frame.yaw += turn(yaw - frame.yaw);
        frame.pitch = pitch;
        if stride > 0.05 {
            let heading = (-delta.x).atan2(delta.z).to_degrees();
            frame.body += turn(heading - frame.body) * 0.1;
        }
        let neck = turn(frame.yaw - frame.body).clamp(-75., 75.);
        frame.body = frame.yaw - neck * 0.9;

        // A quadratic through consecutive heights rounds the jump arc.
        // Bound its slope so it cannot cross a floor or overshoot the apex.
        self.curve = if grounded && delta.y < 0. {
            delta.y
        } else if self.rise == 0. {
            0.
        } else {
            ((self.rise - delta.y) * 0.5).clamp(-delta.y.abs(), delta.y.abs())
        };
        self.rise = delta.y;
    }

    fn height_offset(&self, alpha: f32) -> f32 {
        self.curve * alpha * (1. - alpha)
    }

    fn swing(&self, alpha: f32) -> f32 {
        // Mining restarts before an eight-tick punch finishes. Interpolate
        // through the wrap, without delaying a new stroke until the old one ends.
        let start = self.previous.swing;
        let delta = self.current.swing - start;
        (start + (if delta < 0. { delta + 1. } else { delta }) * alpha).fract()
    }

    fn pose(&self, kind: u8, age: f32, alpha: f32) -> Pose {
        let a = self.previous;
        let b = self.current;
        Pose {
            kind,
            age,
            swing: self.swing(alpha),
            body: a.body + turn(b.body - a.body) * alpha,
            yaw: a.yaw + (b.yaw - a.yaw) * alpha,
            pitch: a.pitch + (b.pitch - a.pitch) * alpha,
            limb: self.distance - b.speed * (1. - alpha),
            speed: a.speed + (b.speed - a.speed) * alpha,
        }
    }
}

pub(super) struct Actors {
    local: Motion,
    hand: Hand,
    motions: HashMap<i32, Motion>,
    names: Batch,
    name_shadows: Batch,
}
impl Actors {
    pub fn new(p: &Player) -> Self {
        Self {
            local: Motion::new(p.yaw, p.pitch),
            hand: Hand {
                stack: p.held(),
                selected: p.inv.selected,
                prev: 0.,
                progress: 0.,
            },
            motions: HashMap::new(),
            names: Batch::default(),
            name_shadows: Batch::default(),
        }
    }

    pub fn tick(&mut self, w: &World, p: &Player) {
        self.hand.tick(p);
        self.local
            .advance(p.pos - p.prev_pos, p.yaw, p.pitch, p.on_ground, p.swing);
        for e in w.entities.iter().filter(|e| e.kind == 0 || e.kind >= 48) {
            let motion = self
                .motions
                .entry(e.id)
                .or_insert_with(|| Motion::new(e.yaw, e.pitch));
            motion.tick = w.ticks;
            motion.advance(e.pos - e.prev_pos, e.yaw, e.pitch, e.on_ground, e.swing);
        }
        self.motions.retain(|_, motion| motion.tick == w.ticks);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        w: &World,
        p: &Player,
        media: &mut Media,
        b: &mut Batch,
        t: &Textures,
        s: &Scene,
        ui: &Ui,
    ) {
        for e in &w.entities {
            let motion = if e.kind == 0 || e.kind >= 48 {
                self.motions.get(&e.id)
            } else {
                None
            };
            let mut pos = if e.kind == 9 {
                e.center()
            } else {
                e.prev_pos.lerp(e.pos, s.alpha)
            };
            if let Some(m) = motion {
                pos.y += m.height_offset(s.alpha);
            }
            // A name can still be on screen when the model is outside its draw range.
            if e.kind == 0 && !e.name.is_empty() && p.pos.distance_squared(e.pos) <= 128. * 128. {
                nameplate(
                    &mut self.names,
                    &mut self.name_shadows,
                    ui.font(),
                    s,
                    pos,
                    &e.name,
                );
            }
            let r = match e.kind {
                9 => 4.,
                53 => 12.,
                _ => 2.,
            };
            let range: f32 = match e.kind {
                1 | 10 => 32.,
                53 => 384.,
                _ => 96.,
            };
            if s.eye.distance_squared(pos) > range * range || !s.frustum.visible(pos, r) {
                continue;
            }
            let light = w.brightness(
                (pos + Vec3::Y * if e.kind >= 48 || e.kind == 0 { 1. } else { 0. })
                    .floor()
                    .as_ivec3(),
            );
            let age = e.age as f32 + s.alpha;
            let radius = match e.kind {
                1 => 0.15,
                9 | 10 => 0.,
                52 => 1.,
                53 => 3.,
                90 | 91 => 0.7,
                _ => 0.5,
            };
            if radius > 0. {
                shadow(w, b, t, s, pos, radius);
            }
            match e.kind {
                1 => dropped(b, t, s, e.stack, pos, age, e.id, light),
                9 => painting(w, b, t, e),
                10 => arrow(b, t, e, pos, light),
                20 => {
                    let fuse = e.fuse as f32 - s.alpha + 1.;
                    let swell = 1. + (1. - fuse / 10.).clamp(0., 1.).powi(4) * 0.3;
                    let mat = Mat4::from_translation(pos) * scale(swell);
                    block(b, t, 46, mat, light);
                    if e.fuse / 5 % 2 == 0 {
                        for i in 0..6 {
                            b.quad(
                                transformed(face(Vec3::splat(-0.501), Vec3::splat(0.501), i), mat),
                                FULL,
                                Color::new(1., 1., 1., (1. - fuse / 100.) * 0.8),
                                WHITE_LIGHT,
                            );
                        }
                        b.flush(None);
                    }
                }
                _ => {
                    // A spawn packet may arrive between simulation ticks.
                    let sample = |m: &Motion| m.pose(e.kind, age, s.alpha);
                    let pose = motion.map_or_else(|| sample(&Motion::new(e.yaw, e.pitch)), sample);
                    let mut base = Mat4::from_translation(pos) * ry(-pose.body);
                    if e.death_time > 0 {
                        let tilt = ((e.death_time as f32 + s.alpha - 1.) * 0.08).sqrt().min(1.);
                        base *= rz(tilt * if e.kind == 52 { 180. } else { 90. });
                    }
                    if e.kind == 53 {
                        base *= scale(6.);
                    }
                    if e.kind == 50 && e.fuse > 0 {
                        let fuse = (e.fuse as f32 / 30.).min(1.);
                        let wobble = 1. + (fuse * 100.).sin() * fuse * 0.01;
                        let h = (1. + fuse.powi(4) * 0.4) * wobble;
                        base *= Mat4::from_scale(vec3(h, (1. + fuse.powi(4) * 0.1) / wobble, h));
                    }
                    base *= model_space();
                    let mut model = Model {
                        b,
                        light,
                        hurt: e.hurt_time > 0 || e.health <= 0,
                    };
                    match e.kind {
                        50 | 90 | 91 => {
                            model.quad_mob(base, &pose, false);
                            if e.kind == 50 && (e.fuse / 3) % 2 == 1 {
                                model.b.draw(Some(&t.creeper));
                                model.b.tint(Color::new(1., 1., 1., e.fuse as f32 / 150.));
                                model.b.flush(None);
                            } else {
                                model.b.flush(Some(match e.kind {
                                    50 => &t.creeper,
                                    90 => &t.pig,
                                    _ => &t.sheep,
                                }));
                            }
                            if e.kind == 91 && !e.sheared {
                                model.quad_mob(base, &pose, true);
                                model.b.flush(Some(&t.fur));
                            }
                        }
                        52 => {
                            model.spider(base, &pose, false);
                            model.b.flush(Some(&t.spider));
                            model.light = 1.;
                            model.spider(base, &pose, true);
                            model.b.flush(Some(&t.eyes));
                        }
                        _ => {
                            let skin = if e.kind == 0 {
                                media.skin(&e.name)
                            } else {
                                None
                            };
                            let texture = skin.as_ref().unwrap_or(match e.kind {
                                51 => &t.skeleton,
                                53 | 54 => &t.zombie,
                                _ => &t.skin,
                            });
                            model.humanoid(t, texture, base, &pose, &e.armor, e.stack);
                        }
                    }
                }
            }
            if e.fire > 0 && !matches!(e.kind, 9 | 10) {
                burning(b, t, s, pos, if e.kind == 1 { 0.35 } else { 1.9 });
            }
        }
        if ui.options.third_person {
            let pos = p.prev_pos.lerp(p.pos, s.alpha);
            let light = w.brightness(p.eye().floor().as_ivec3());
            let skin = media.skin(&p.name);
            let mut pose = self.local.pose(0, s.time, s.alpha);
            // Mouse look is already sampled every frame; don't delay it a tick.
            pose.yaw = p.yaw;
            pose.pitch = p.pitch;
            shadow(w, b, t, s, pos, 0.5);
            let base = Mat4::from_translation(pos) * ry(-pose.body) * model_space();
            Model {
                b,
                light,
                hurt: p.hurt_time > 0,
            }
            .humanoid(
                t,
                skin.as_ref().unwrap_or(&t.skin),
                base,
                &pose,
                &p.inv.armor,
                p.held(),
            );
            if p.fire > 0 {
                burning(b, t, s, pos, 1.9);
            }
        }
    }

    pub fn draw_names(&mut self, prog: &Programs, font: &PixelFont) {
        if self.names.meshes().is_empty() {
            return;
        }
        // Java draws opaque glyphs on both sides of the depth test, but only
        // draws the offset shadow where the world doesn't hide it.
        gl_use_material(&prog.objects);
        self.name_shadows.flush(Some(&font.texture));
        gl_use_material(&prog.overlay);
        self.names.flush(Some(&font.texture));
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axe_handle_meets_the_palm_and_head_points_forward() {
        let axe = sprite_transform(grip(Mat4::IDENTITY, 258), false);
        // Item sprites are mirrored in X and grow upward in Y.
        let handle = axe.transform_point3(vec3(13.5, 2.5, -0.5) / 16.);
        let head = axe.transform_point3(vec3(4.5, 11.5, -0.5) / 16.);
        assert!(handle.distance(vec3(-1., 10., -2.)) < 1.5);
        assert!(head.z < -10. && head.y < handle.y);
    }

    #[test]
    fn punches_interpolate_through_repeats_and_release() {
        let mut world = World::new(16, 16, 16);
        let mut player = Player::new("Miner", &world);
        let mut actors = Actors::new(&player);
        let remote = Entity::new(0, Vec3::ZERO);
        let id = remote.id;
        world.entities.push(remote);
        let mut previous = 0.;
        // Two four-tick mining strokes, then let the final stroke finish.
        for tick in [1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 4, 5, 6, 7, 0] {
            let progress = tick as f32 / 8.;
            player.swing = progress + 0.01;
            world.entities[0].swing = player.swing;
            actors.tick(&world, &player);
            let mid = actors.local.swing(0.5);
            assert!((actors.local.swing(0.) - previous).abs() < 1e-6);
            assert!((actors.local.swing(1.) - progress).abs() < 1e-6);
            assert!(mid > previous && mid < if tick == 0 { 1. } else { progress });
            assert_eq!(actors.motions[&id].pose(0, 0., 0.5).swing, mid);
            previous = progress;
        }
        player.swing = 0.;
        actors.tick(&world, &player);
        assert_eq!(actors.local.swing(0.5), 0.);
    }

    #[test]
    fn head_turns_across_wrap_while_body_catches_up() {
        for kind in [0, 90] {
            let mut motion = Motion::new(170., 10.);
            motion.advance(Vec3::ZERO, -130., -20., true, 0.);
            let half = motion.pose(kind, 1., 0.5);
            assert!((half.yaw - 200.).abs() < 0.001);
            assert_eq!(half.pitch, -5.);
            assert!(half.body > 170. && half.body < half.yaw);
            let model = ry(-half.body) * model_space() * half.head();
            let forward = model.transform_vector3(-Vec3::Z).normalize();
            assert!(forward.abs_diff_eq(indev::entity::look(-160., -5.), 0.001));
            for _ in 0..50 {
                motion.advance(Vec3::ZERO, -130., -20., true, 0.);
            }
            let end = motion.pose(kind, 51., 1.);
            assert!((end.body - end.yaw).abs() < 0.5);
        }
    }

    #[test]
    fn gait_is_continuous_across_start_and_stop() {
        let mut motion = Motion::new(0., 0.);
        motion.advance(Vec3::Z * 0.2, 0., 0., true, 0.);
        let half = motion.pose(0, 0.5, 0.5);
        let end = motion.pose(0, 1., 1.);
        assert!(half.step() > 0. && half.step() < end.step());
        assert!(half.limb > 0. && half.limb < end.limb);
        motion.advance(Vec3::ZERO, 0., 0., true, 0.);
        let start = motion.pose(0, 1., 0.);
        assert!((start.step() - end.step()).abs() < 0.0001);
        let rest = motion.pose(0, 2., 1.);
        assert!(rest.speed > 0. && rest.speed < end.speed);
    }

    #[test]
    fn jumping_rounds_the_arc_without_overshooting_the_floor_or_apex() {
        let mut motion = Motion::new(0., 0.);
        for dy in [0.42, 0.33, 0.12, 0.01, -0.07, -0.18, -0.02, 0.] {
            motion.advance(Vec3::Y * dy, 0., 0., dy == -0.02, 0.);
            let height = |a| dy * a + motion.height_offset(a);
            assert_eq!(height(0.), 0.);
            assert_eq!(height(1.), dy);
            for i in 0..16 {
                let step = height((i + 1) as f32 / 16.) - height(i as f32 / 16.);
                assert!(step * dy >= 0.);
            }
            if dy == 0.33 {
                assert!(height(0.5) > dy * 0.5);
            }
            if dy == -0.02 {
                assert!(height(0.5) < dy * 0.5);
            }
        }
    }
}

fn model_space() -> Mat4 {
    Mat4::from_scale(vec3(1., -1., -1.) / 16.) * translate(0., -24., 0.)
}

fn shadow(w: &World, b: &mut Batch, t: &Textures, s: &Scene, pos: Vec3, r: f32) {
    let opacity = (1. - s.eye.distance_squared(pos) / 256.).max(0.);
    if opacity == 0. {
        return;
    }
    let a = (pos - Vec3::splat(r)).floor().as_ivec3();
    let c = (pos + Vec3::splat(r)).floor().as_ivec3();
    for x in a.x..=c.x {
        for z in a.z..=c.z {
            for y in (a.y - 1..=pos.y.floor() as i32).rev() {
                let cell = ivec3(x, y, z);
                let id = w.get(cell);
                if !item::solid(id) {
                    continue;
                }
                let floor = y as f32 + if id == 44 { 0.5 } else { 1. };
                let amount =
                    (opacity - 0.5 * (pos.y - floor)) * 0.5 * w.brightness(cell + IVec3::Y);
                if floor <= pos.y + 0.02 && amount > 0.025 {
                    let x = x as f32;
                    let z = z as f32;
                    let lo = vec3(x.max(pos.x - r), floor + 0.002, z.max(pos.z - r));
                    let hi = vec3(
                        (x + 1.).min(pos.x + r),
                        floor + 0.002,
                        (z + 1.).min(pos.z + r),
                    );
                    let uv = vec4(lo.x - pos.x, lo.z - pos.z, hi.x - pos.x, hi.z - pos.z)
                        / (r * 2.)
                        + Vec4::splat(0.5);
                    b.quad(
                        face(lo, hi, 1),
                        uv,
                        Color::new(1., 1., 1., amount),
                        WHITE_LIGHT,
                    );
                }
                break;
            }
        }
    }
    b.flush(Some(&t.shadow));
}
fn burning(b: &mut Batch, t: &Textures, s: &Scene, pos: Vec3, height: f32) {
    let mut width = height * 0.24;
    let mut y = 0.;
    let mut i = 0;
    while y < height * 0.8 {
        let c = pos
            + Vec3::Y * (y + width)
            + (s.eye - pos).normalize_or_zero() * (width + 0.01 * i as f32);
        b.quad(
            plane(c, s.right * width, Vec3::Y * width),
            FULL,
            WHITE,
            tile(31 + 16 * (i & 1), 0xf0),
        );
        y += width * 0.9;
        width *= 0.93;
        i += 1;
    }
    b.flush(Some(&t.terrain));
}
fn nameplate(
    names: &mut Batch,
    shadows: &mut Batch,
    font: &PixelFont,
    s: &Scene,
    pos: Vec3,
    name: &str,
) {
    // RenderLiving.renderLivingLabel anchors the top of the text at eye height + 0.8.
    let right = s.right * 0.05;
    let down = -s.up * 0.05;
    let center = pos + Vec3::Y * 2.42 + down * 4.;
    let half = font.width(name) as f32 * 0.5;
    if !s.frustum.visible(center, (half + 8.) * 0.05) {
        return;
    }
    let shadow = right + down - s.right.cross(s.up) * 0.0025;
    let mut mid = center + right * (4. - half);
    let base = if name.eq_ignore_ascii_case("MrLordSith") {
        0xffff00
    } else {
        0xffffff
    };
    for (_, ch, color) in glyphs(name, base) {
        if ch != ' ' {
            let id = if ch.is_ascii() { ch as u8 } else { b'?' };
            let quad = plane(mid, right * 4., -down * 4.);
            let data = tile(id, 0xf0);
            names.quad(quad, FULL, tint(rgb(color)), data);
            shadows.quad(quad.map(|v| v + shadow), FULL, grey(80. / 255.), data);
        }
        mid += right * font.advance(ch) as f32;
    }
}
fn arrow(b: &mut Batch, t: &Textures, e: &Entity, pos: Vec3, light: f32) {
    let dir = if e.vel.length_squared() > 0.0001 {
        e.vel.normalize()
    } else {
        e.look()
    };
    let shake = e.shake.max(0) as f32;
    let rot = Quat::from_rotation_arc(Vec3::X, dir)
        * Quat::from_rotation_z((-shake * (shake * 3.).sin()).to_radians())
        * Quat::from_rotation_x(PI / 4.);
    let dir = rot * Vec3::X;
    let p = pos - dir * 0.225;
    let y = rot * Vec3::Y * 0.1125;
    let z = rot * Vec3::Z * 0.1125;
    for axis in [y, z] {
        b.quad(
            plane(p, dir * 0.45, axis),
            vec4(0., 0., 0.5, 0.15625),
            grey(light),
            WHITE_LIGHT,
        );
    }
    b.quad(
        plane(p - dir * 0.39375, z, y),
        vec4(0., 0.15625, 0.15625, 0.3125),
        grey(light),
        WHITE_LIGHT,
    );
    b.flush(Some(&t.arrows));
}
fn painting(w: &World, b: &mut Batch, t: &Textures, e: &Entity) {
    let (width, height, u, v) = indev::entity::painting(&e.name);
    let mat = Mat4::from_translation(e.center()) * ry(e.direction as f32 * 90.);
    for x in 0..width / 16 {
        for y in 0..height / 16 {
            let lo = vec3(
                x as f32 - width as f32 / 32.,
                y as f32 - height as f32 / 32.,
                -1. / 32.,
            );
            let hi = lo + vec3(1., 1., 1. / 16.);
            let center = mat.transform_point3((lo + hi) * 0.5);
            let light = w.brightness(center.floor().as_ivec3());
            for side in 0..6 {
                let tex = match side {
                    2 => {
                        let a = (u + width - 16 * x) as f32;
                        let c = (v + height - 16 * y) as f32;
                        vec4(a - 16., c - 16., a, c)
                    }
                    3 => vec4(192., 0., 208., 16.),
                    0 | 1 => vec4(192., 0., 208., 1.),
                    _ => vec4(192., 0., 193., 16.),
                };
                b.quad(
                    transformed(face(lo, hi, side), mat),
                    tex / 256.,
                    grey(light),
                    WHITE_LIGHT,
                );
            }
        }
    }
    b.flush(Some(&t.art));
}
fn icon(id: u16) -> u8 {
    if id < 256 {
        item::texture(id as u8, 2, 0)
    } else {
        item::icon(id)
    }
}
fn block(b: &mut Batch, t: &Textures, id: u8, m: Mat4, light: f32) {
    block_faces(id, m, |q, uv, normal, tex| {
        b.quad(q, uv, grey(light * diffuse(normal)), tile(tex, 0xf0));
    });
    b.flush(Some(&t.terrain));
}

fn block_faces(id: u8, m: Mat4, mut emit: impl FnMut([Vec3; 4], Vec4, Vec3, u8)) {
    let lo = Vec3::splat(-0.5);
    let mut hi = Vec3::splat(0.5);
    if id == 44 {
        hi.y = 0.;
    } else if id == 60 {
        hi.y = 0.4375;
    }
    for (s, n) in N.iter().enumerate() {
        let tex = item::texture(id, s as u8, 0);
        let f = if s < 2 { 1. } else { hi.y - lo.y };
        emit(
            transformed(face(lo, hi, s), m),
            vec4(0., 0., 1., f),
            m.transform_vector3(n.as_vec3()),
            tex,
        );
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn dropped(
    b: &mut Batch,
    t: &Textures,
    s: &Scene,
    stack: Stack,
    pos: Vec3,
    age: f32,
    id: i32,
    light: f32,
) {
    if stack.empty() {
        return;
    }
    let mut rng = Rng::new(187);
    let phase = id as f32 * 1.618034;
    let center = pos + Vec3::Y * (0.1 + (age / 10. + phase).sin() * 0.1);
    let count = match stack.count {
        0 | 1 => 1,
        2..=5 => 2,
        6..=20 => 3,
        _ => 4,
    };
    for i in 0..count {
        let c = if i == 0 {
            center
        } else {
            center + (rng.point() - Vec3::splat(0.5)) * 0.3
        };
        if cube(stack.id) {
            block(
                b,
                t,
                stack.id as u8,
                Mat4::from_translation(c) * Mat4::from_rotation_y(age / 20. + phase) * scale(0.25),
                light,
            );
        } else {
            b.quad(
                plane(c + Vec3::Y * 0.125, s.right * 0.25, Vec3::Y * 0.25),
                FULL,
                grey(light),
                tile(icon(stack.id), 0xf0),
            );
        }
    }
    if !cube(stack.id) {
        b.flush(Some(if stack.id < 256 { &t.terrain } else { &t.items }));
    }
}
fn grip(arm: Mat4, id: u16) -> Mat4 {
    // RenderPlayer's offsets are already in arm pixels, including the
    // quarter-pixel X shift for tools. The arm carries the world scale.
    let m = arm * translate(-1., 7., 1.);
    if id < 256 {
        m * translate(0., 3., -5.) * rx(20.) * ry(45.) * Mat4::from_scale(vec3(6., -6., 6.))
    } else {
        m * translate(0.25, 3., -3.) * scale(6.) * rz(60.) * rx(-90.) * rz(20.) * ry(-80.)
    }
}

fn sprite_transform(mat: Mat4, first: bool) -> Mat4 {
    mat * translate(0., -0.3, 0.)
        * scale(if first { 1.5 } else { 2.125 })
        * ry(50.)
        * rz(if first { -25. } else { -50. })
        * translate(-0.9375, -0.0625, 0.)
}

fn held_model(b: &mut Batch, t: &Textures, stack: Stack, mat: Mat4, light: f32, first: bool) {
    if cube(stack.id) {
        block(b, t, stack.id as u8, mat, light);
        return;
    }
    let data = tile(icon(stack.id), 0xf0);
    sprite_faces(sprite_transform(mat, first), |q, uv, normal| {
        b.quad(q, uv, grey(light * diffuse(normal)), data);
    });
    b.flush(Some(if stack.id < 256 { &t.terrain } else { &t.items }));
}

fn sprite_faces(m: Mat4, mut emit: impl FnMut([Vec3; 4], Vec4, Vec3)) {
    let d = 1. / 16.;
    let lo = vec3(0., 0., -d);
    let hi = vec3(1., 1., 0.);
    // Texture the four thin sides of every slice with the center texel.
    // Alpha testing leaves exactly the silhouette of the item, including holes.
    for side in [0, 1, 4, 5] {
        let normal = m.transform_vector3(N[side].as_vec3());
        for i in 0..16 {
            let f = i as f32 * d;
            let sample = 1. - f - d * 0.5;
            let (mut a, mut c) = (lo, hi);
            let uv = if side < 2 {
                a.y = f;
                c.y = f + d;
                if side == 0 {
                    vec4(0., sample, 1., sample)
                } else {
                    vec4(1., sample, 0., sample)
                }
            } else {
                a.x = f;
                c.x = f + d;
                vec4(sample, 0., sample, 1.)
            };
            emit(transformed(face(a, c, side), m), uv, normal);
        }
    }
    // Draw the broad faces last: the inventory has no depth buffer.
    for s in 2..4 {
        let uv = if s == 3 { vec4(1., 0., 0., 1.) } else { FULL };
        emit(
            transformed(face(lo, hi, s), m),
            uv,
            m.transform_vector3(N[s].as_vec3()),
        );
    }
}

// Orthographic view of the same right arm and equipment as in third person.
// The camera looks along +Z in the model's Y-down coordinates.
pub(crate) fn avatar_item(id: u16, yaw: f32, mut draw: impl FnMut([Vec2; 4], u8, Vec4, f32)) {
    let arm = Mat4::from_rotation_y(-yaw) * translate(-5., 2., 0.) * Mat4::from_rotation_z(0.1);
    let m = grip(arm, id);
    let mut project = |q: [Vec3; 4], uv: Vec4, n: Vec3, tex| {
        if n.z < 0. {
            let [a, b, c, d] = q.map(Vec3::truncate);
            draw([a, d, c, b], tex, uv, diffuse(vec3(n.x, -n.y, n.z)));
        }
    };
    if cube(id) {
        block_faces(id as u8, m, project);
    } else {
        let tex = icon(id);
        sprite_faces(sprite_transform(m, false), |q, uv, n| {
            project(q, uv, n, tex)
        });
    }
}

struct Hand {
    stack: Stack,
    selected: usize,
    prev: f32,
    progress: f32,
}
impl Hand {
    fn tick(&mut self, p: &Player) {
        let held = p.held();
        self.prev = self.progress;
        let target = if self.selected == p.inv.selected && self.stack.id == held.id {
            1.
        } else {
            0.
        };
        self.progress += (target - self.progress).clamp(-0.4, 0.4);
        if self.progress < 0.1 {
            self.stack = held;
            self.selected = p.inv.selected;
        }
    }
}

impl Actors {
    pub fn draw_hand(
        &self,
        w: &World,
        p: &Player,
        media: &mut Media,
        b: &mut Batch,
        t: &Textures,
        s: &Scene,
    ) {
        let light = w.brightness(p.eye().floor().as_ivec3());
        let equip = self.hand.prev + (self.hand.progress - self.hand.prev) * s.alpha;
        let swing = self.local.swing(s.alpha);
        let a = (swing.sqrt() * PI).sin();
        let c = (swing.sqrt() * TAU).sin();
        let d = (swing * PI).sin();
        let e = (swing * swing * PI).sin();
        if self.hand.stack.empty() {
            let m = translate(
                -a * 0.3 + 0.64,
                c * 0.4 - 0.6 - (1. - equip) * 0.6,
                -d * 0.4 - 0.72,
            ) * ry(45. + a * 70.)
                * rz(-e * 20.)
                * translate(-0.2, -0.3, 0.1)
                * rz(120.)
                * rx(200.)
                * ry(-135.)
                * scale(1. / 16.)
                * translate(1., 2., 0.)
                * Mat4::from_rotation_z(0.1);
            let skin = media.skin(&p.name);
            Model {
                b,
                light,
                hurt: false,
            }
            .part(m, [40, 16], [-3, -2, -2], [4, 12, 4], 0., false);
            b.flush(Some(skin.as_ref().unwrap_or(&t.skin)));
        } else {
            let m = translate(
                -a * 0.4 + 0.56,
                c * 0.2 - 0.52 - (1. - equip) * 0.6,
                -d * 0.2 - 0.72,
            ) * ry(45. - e * 20.)
                * rz(-a * 20.)
                * rx(-a * 80.)
                * scale(0.4);
            held_model(b, t, self.hand.stack, m, light, true);
        }
    }
}
