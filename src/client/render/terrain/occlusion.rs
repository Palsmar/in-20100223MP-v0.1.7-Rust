use super::*;

const WIDTH: usize = 32;
const HEIGHT: usize = 24;

// A depth is valid for an entire screen tile, not just its center ray.
// This lets the floor hide caves even when the horizon is in view.
pub(super) struct Depth {
    clip: Mat4,
    tiles: [[f32; WIDTH]; HEIGHT],
}

impl Depth {
    pub(super) fn new(w: &World, view: Mat4, projection: Mat4) -> Self {
        let mut depth = Self {
            clip: projection * view,
            tiles: [[f32::INFINITY; WIDTH]; HEIGHT],
        };
        let camera = view.inverse();
        let eye = camera.w_axis.truncate();
        let right = camera.x_axis.truncate() / projection.x_axis.x;
        let up = camera.y_axis.truncate() / projection.y_axis.y;
        let forward = -camera.z_axis.truncate();
        // If the near plane clips into a wall we may not see its front face.
        let near = eye + forward * 0.05;
        let extent = (right.abs() + up.abs()) * 0.05 + Vec3::splat(0.002);
        let lo = (near - extent).floor().as_ivec3();
        let hi = (near + extent).floor().as_ivec3();
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    if item::opaque(w.get(ivec3(x, y, z))) {
                        return depth;
                    }
                }
            }
        }

        let dx = right / WIDTH as f32;
        let dy = up / HEIGHT as f32;
        let radius = dx.abs() + dy.abs();
        for (y, row) in depth.tiles.iter_mut().enumerate() {
            let start = forward - right - up + dx + dy * (2 * y + 1) as f32;
            for (x, tile) in row.iter_mut().enumerate() {
                let ray = start + dx * (2 * x) as f32;
                // At fixed view depth the ray bundle is a rectangle in world
                // space. Only a completely solid enclosing box proves coverage.
                // Missing a thin wall just leaves extra geometry to draw.
                for t in [
                    1., 2., 3., 4., 5., 6., 8., 10., 12., 15., 18., 22., 28., 36.,
                ] {
                    let center = eye + ray * t;
                    if !item::opaque(w.get(center.floor().as_ivec3())) {
                        continue;
                    }
                    let r = radius * t + Vec3::splat(0.002);
                    if solid(
                        w,
                        (center - r).floor().as_ivec3(),
                        (center + r).floor().as_ivec3(),
                    ) {
                        *tile = t;
                        break;
                    }
                }
            }
        }
        depth
    }

    pub(super) fn hidden(&self, base: IVec3, bottom: i32, top: i32) -> bool {
        // Pad for fluids, wall torches and fire extending beyond their cell.
        let mut low = Vec2::ONE;
        let mut high = Vec2::NEG_ONE;
        let mut nearest = f32::INFINITY;
        for y in [bottom as f32 - 0.5, top as f32 + 0.5] {
            for z in [base.z as f32 - 0.5, base.z as f32 + 16.5] {
                for x in [base.x as f32 - 0.5, base.x as f32 + 16.5] {
                    let p = self.clip * vec4(x, y, z, 1.);
                    if p.w <= 1. {
                        return false;
                    }
                    nearest = nearest.min(p.w);
                    let ndc = vec2(p.x, p.y) / p.w;
                    low = low.min(ndc);
                    high = high.max(ndc);
                }
            }
        }
        let scale = vec2(WIDTH as f32, HEIGHT as f32) * 0.5;
        let a = ((low + Vec2::splat(0.9999)) * scale)
            .max(Vec2::ZERO)
            .as_ivec2();
        let b = ((high + Vec2::splat(1.0001)) * scale)
            .min(scale * 2. - Vec2::ONE)
            .as_ivec2();
        self.tiles[a.y as usize..=b.y as usize].iter().all(|row| {
            row[a.x as usize..=b.x as usize]
                .iter()
                .all(|&d| d < nearest)
        })
    }
}

pub(super) fn solid(w: &World, a: IVec3, b: IVec3) -> bool {
    if !w.contains(a) || !w.contains(b) {
        return false;
    }
    (a.y..=b.y).all(|y| {
        (a.z..=b.z).all(|z| {
            let start = w.index(ivec3(a.x, y, z));
            w.blocks[start..=start + (b.x - a.x) as usize]
                .iter()
                .all(|&id| item::opaque(id))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shallow_view_keeps_the_horizon_but_rejects_buried_sections() {
        let mut w = World::new(96, 64, 96);
        let start = w.index(ivec3(0, 25, 0));
        let end = w.index(ivec3(0, 33, 0));
        w.blocks[start..end].fill(2);
        let eye = vec3(40., 34.62, 8.);
        let view = Mat4::look_at_rh(eye, eye + vec3(0., -0.6, 1.), Vec3::Y);
        let proj = Mat4::perspective_rh_gl(70f32.to_radians(), 1.8, 0.05, 512.);
        let depth = Depth::new(&w, view, proj);
        assert!(depth.hidden(ivec3(32, 0, 64), 0, 16));
        assert!(!depth.hidden(ivec3(32, 32, 64), 32, 40));
        assert!(!depth.hidden(ivec3(32, 32, 0), 32, 33));
    }

    #[test]
    fn wall_openings_and_partial_blocks_do_not_occlude() {
        let mut w = World::new(96, 64, 96);
        let eye = vec3(40., 24., 8.);
        let view = Mat4::look_at_rh(eye, eye + Vec3::Z, Vec3::Y);
        let proj = Mat4::perspective_rh_gl(70f32.to_radians(), 1.8, 0.05, 512.);
        for y in 16..32 {
            for z in 12..16 {
                let start = w.index(ivec3(32, y, z));
                w.blocks[start..start + 16].fill(1);
            }
        }
        let behind = ivec3(32, 16, 64);
        assert!(Depth::new(&w, view, proj).hidden(behind, 16, 32));
        for id in [0, 18, 20, 44, 60, 9] {
            for z in 12..16 {
                let i = w.index(ivec3(40, 24, z));
                w.blocks[i] = id;
            }
            assert!(!Depth::new(&w, view, proj).hidden(behind, 16, 32));
        }
    }
}
