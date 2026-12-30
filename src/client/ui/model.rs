use super::*;

// Positions are in menu pixels, with +Y down. All three visible faces are
// affine projections, so a textured quad per face needs no depth buffer.
impl Frame<'_> {
    pub(in super::super) fn block(
        &self,
        id: u8,
        meta: u8,
        center: Vec2,
        size: f32,
        yaw: f32,
        pitch: f32,
    ) {
        self.block_scaled(id, meta, center, Vec2::splat(size), yaw, pitch);
    }

    pub(super) fn block_scaled(
        &self,
        id: u8,
        meta: u8,
        center: Vec2,
        size: Vec2,
        yaw: f32,
        pitch: f32,
    ) {
        let (s, c) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let height = match id {
            44 => 0.5,
            60 => 15. / 16.,
            _ => 1.,
        };
        let point = |x: f32, y: f32, z: f32| {
            center + size * vec2(c * x + s * z, cp * y + sp * (c * z - s * x))
        };
        let top = 0.5 - height;
        let x = if s >= 0. { -0.5 } else { 0.5 };
        let z = if c >= 0. { 0.5 } else { -0.5 };
        let side = |index, points, shade, h| {
            let tile = item::texture(id, index, meta) as i32;
            let source = Rect::new(
                (tile % 16 * 16) as f32,
                (tile / 16 * 16) as f32 + 16. - h,
                16.,
                h,
            );
            self.quad(&self.terrain, points, source, shade);
        };
        side(
            if x < 0. { 4 } else { 5 },
            [
                point(x, top, x),
                point(x, top, -x),
                point(x, 0.5, -x),
                point(x, 0.5, x),
            ],
            0.67,
            height * 16.,
        );
        side(
            if z > 0. { 3 } else { 2 },
            [
                point(-z, top, z),
                point(z, top, z),
                point(z, 0.5, z),
                point(-z, 0.5, z),
            ],
            0.83,
            height * 16.,
        );
        side(
            1,
            [
                point(-0.5, top, -0.5),
                point(0.5, top, -0.5),
                point(0.5, top, 0.5),
                point(-0.5, top, 0.5),
            ],
            1.,
            16.,
        );
    }

    pub(super) fn avatar(&self, x: i32, y: i32, p: &Player) {
        let skin = self.skin.as_ref().unwrap_or(&self.steve);
        let angle = |delta: i32| (delta as f32 / 40.).atan() * 20f32.to_radians();
        let yaw = angle(self.mx - x);
        let pitch = angle(self.my - y + 50);
        let scale = 30. / 16.;
        let neck = vec2(x as f32, y as f32 - 24. * scale);
        let (s, c) = yaw.sin_cos();
        let head_yaw = (yaw * 2.).sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let part = |texture: &Texture2D,
                    uv: Vec2,
                    offset: Vec2,
                    size: Vec3,
                    border: f32,
                    mirror: bool,
                    head: bool| {
            let (sin, cos) = if head { head_yaw } else { (s, c) };
            let p = |x: f32, y: f32, z: f32| {
                // Pitch about the neck before yaw, not about the cube center.
                // +Z is the face, so looking down moves its front edge down.
                let y = y + offset.y;
                let (y, z) = if head {
                    (y * cp + z * sp, z * cp - y * sp)
                } else {
                    (y, z)
                };
                neck + scale * vec2((x + offset.x) * cos + z * sin, y)
            };
            let half = size * 0.5 + Vec3::splat(border);
            let (w, h, d) = (half.x, half.y, half.z);
            let (tw, th, td) = (size.x, size.y, size.z);
            let rect = |u: f32, v: f32, width: f32, height: f32| {
                // The original skin layout is 64x32, including the upper half
                // of a modern 64x64 skin. Left limbs use mirrored right limbs.
                let pixels = texture.width() / 64.;
                let left = if mirror { u + width } else { u };
                Rect::new(
                    (uv.x + left) * pixels,
                    (uv.y + v) * pixels,
                    if mirror {
                        -width * pixels
                    } else {
                        width * pixels
                    },
                    height * pixels,
                )
            };
            let side = if sin > 0. { -w } else { w };
            let back = if sin > 0. { -d } else { d };
            let side_u = if (sin > 0.) ^ mirror { 0. } else { td + tw };
            self.quad(
                texture,
                [
                    p(side, -h, back),
                    p(side, -h, -back),
                    p(side, h, -back),
                    p(side, h, back),
                ],
                rect(side_u, td, td, th),
                0.72,
            );
            if head && sp != 0. {
                let (edge, u, shade) = if sp > 0. {
                    (-h, td, 1.)
                } else {
                    (h, td + tw, 0.64)
                };
                self.quad(
                    texture,
                    [
                        p(-w, edge, -d),
                        p(w, edge, -d),
                        p(w, edge, d),
                        p(-w, edge, d),
                    ],
                    rect(u, 0., tw, td),
                    shade,
                );
            }
            self.quad(
                texture,
                [p(-w, -h, d), p(w, -h, d), p(w, h, d), p(-w, h, d)],
                rect(td, td, tw, th),
                0.95,
            );
        };
        let armor = |index: usize| {
            let id = p.inv.armor[index].id;
            (298..=317)
                .contains(&id)
                .then(|| &self.armor[(id as usize - 298) / 4][usize::from(index == 2)])
        };
        let head = || {
            let layer = |texture: &Texture2D, u, border| {
                part(
                    texture,
                    vec2(u, 0.),
                    vec2(0., -4.),
                    Vec3::splat(8.),
                    border,
                    false,
                    true,
                )
            };
            layer(skin, 0., 0.);
            layer(skin, 32., 0.5);
            if let Some(texture) = armor(0) {
                layer(texture, 0., 1.);
            }
        };
        // When looking up, the back of the head passes behind the shoulders.
        if sp < 0. {
            head();
        }
        let limb = vec3(4., 12., 4.);
        let near = if s >= 0. { -1. } else { 1. };
        for side in [-near, near] {
            let offset = vec2(2. * side, 18.);
            part(skin, vec2(0., 16.), offset, limb, 0., side > 0., false);
            for i in [2, 3] {
                if let Some(texture) = armor(i) {
                    part(
                        texture,
                        vec2(0., 16.),
                        offset,
                        limb,
                        if i == 2 { 0.5 } else { 1. },
                        side > 0.,
                        false,
                    );
                }
            }
        }
        let arm = |side: f32| {
            let offset = vec2(6. * side, 6.);
            part(skin, vec2(40., 16.), offset, limb, 0., side > 0., false);
            if let Some(texture) = armor(1) {
                part(texture, vec2(40., 16.), offset, limb, 1., side > 0., false);
            }
        };
        arm(-near);
        let body = |texture: &Texture2D, border| {
            part(
                texture,
                vec2(16., 16.),
                vec2(0., 6.),
                vec3(8., 12., 4.),
                border,
                false,
                false,
            )
        };
        body(skin, 0.);
        if let Some(texture) = armor(2) {
            body(texture, 0.5);
        }
        if let Some(texture) = armor(1) {
            body(texture, 1.);
        }
        arm(near);
        let held = p.held();
        if !held.empty() {
            let atlas = if held.id < 256 {
                &self.terrain
            } else {
                &self.items
            };
            crate::render::avatar_item(held.id, yaw, |points, tile, uv, shade| {
                let source = Rect::new(
                    ((tile & 15) as f32 + uv.x) * 16.,
                    ((tile >> 4) as f32 + uv.y) * 16.,
                    (uv.z - uv.x) * 16.,
                    (uv.w - uv.y) * 16.,
                );
                self.quad(atlas, points.map(|v| neck + v * scale), source, shade);
            });
        }
        if sp >= 0. {
            head();
        }
    }
}
