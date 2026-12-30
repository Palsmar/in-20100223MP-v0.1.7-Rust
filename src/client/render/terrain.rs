use super::*;

#[path = "terrain/occlusion.rs"]
mod occlusion;

pub(super) struct Chunk {
    pub(super) opaque: gpu::Layer,
    pub(super) cutout: gpu::Layer,
    pub(super) water: gpu::Layer,
    effects: Vec<IVec3>,
    // Vertical extent of emitted faces, not the whole 16-block section.
    bottom: i32,
    top: i32,
}

#[derive(Default)]
struct Builder {
    opaque: Batch,
    cutout: Batch,
    water: Batch,
}

#[derive(Default)]
pub(super) struct Terrain {
    chunks: Vec<Option<Chunk>>,
    visible: Vec<(i32, usize, IVec3)>,
    mask: Vec<u32>,
    builder: Builder,
    prepared: Option<(Mat4, Mat4, bool)>,
}

impl Terrain {
    pub fn prepare(&mut self, w: &mut World, scene: &Scene, stereo: bool) {
        let camera = (scene.view, scene.projection, stereo);
        if w.dirty.is_empty() && self.prepared == Some(camera) {
            return;
        }
        self.prepared = Some(camera);
        let size = ivec3(w.width + 15, w.height + 15, w.depth + 15) / 16;
        let index = |p: IVec3| ((p.y * size.z + p.z) * size.x + p.x) as usize;
        self.chunks
            .resize_with((size.x * size.y * size.z) as usize, || None);
        for p in w.dirty.drain() {
            if p.cmpge(IVec3::ZERO).all() && p.cmplt(size).all() {
                self.chunks[index(p)] = None;
            }
        }
        self.visible.clear();
        // Stereo has two offset projections; a center-eye occluder is
        // insufficient to prove that both views are covered.
        let bounds = if stereo {
            None
        } else {
            floor_bounds(w, scene.view, scene.projection)
        };
        let (lo, hi) = bounds.unwrap_or((IVec3::ZERO, size));
        let occlusion = (!stereo && bounds.is_none())
            .then(|| occlusion::Depth::new(w, scene.view, scene.projection));
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    let p = ivec3(x, y, z);
                    let c = (p * 16 + IVec3::splat(8)).as_vec3();
                    if !scene.frustum.visible(c, 8.5) {
                        continue;
                    }
                    let i = index(p);
                    let base = p * 16;
                    let (bottom, top) = self.chunks[i]
                        .as_ref()
                        .map_or((base.y, base.y + 16), |chunk| (chunk.bottom, chunk.top));
                    if bottom >= top
                        || occlusion
                            .as_ref()
                            .is_some_and(|depth| depth.hidden(base, bottom, top))
                    {
                        continue;
                    }
                    self.visible
                        .push((scene.eye.distance_squared(c) as i32, i, base));
                }
            }
        }
        self.visible.sort_unstable_by_key(|t| t.0);
        self.mask.resize(6 * 4096, 0);
        // Missing visible chunks only. Nearby edits and the spawn area always
        // take precedence over distant terrain during the first few frames.
        let mut budget = 96;
        for &(_, i, base) in &self.visible {
            if self.chunks[i].is_none() {
                self.chunks[i] = Some(build(w, base, &mut self.mask, &mut self.builder));
                // Recheck with the new tight bounds and finish any remaining builds.
                self.prepared = None;
                budget -= 1;
                if budget == 0 {
                    break;
                }
            }
        }
    }
    pub(super) fn visible_chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.visible
            .iter()
            .filter_map(|t| self.chunks[t.1].as_ref())
    }
    pub fn nearby_effects(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.visible
            .iter()
            .take_while(|t| t.0 < 1024)
            .filter_map(|t| self.chunks[t.1].as_ref())
            .flat_map(|c| c.effects.iter().copied())
    }
}

pub(super) fn cube(id: u16) -> bool {
    id > 0 && id < 256 && !matches!(id, 6 | 37..=40 | 50 | 51 | 55 | 59)
}

fn chest(w: &World, p: IVec3, side: usize) -> u8 {
    if side < 2 {
        return 25;
    }
    let opaque = |q: IVec3| item::opaque(w.get(q));
    for i in 2..6 {
        let pair = p + N[i];
        if w.get(pair) != 54 {
            continue;
        }
        if side / 2 == i / 2 {
            return 26;
        }
        let solid = |s: usize| opaque(p + N[s]) || opaque(pair + N[s]);
        let front = (side | 1) - usize::from(solid(side | 1) && !solid(side & !1));
        let left = (i % 2 == 0) ^ matches!(side, 3 | 4);
        return (if side == front { 42 } else { 58 }) - u8::from(left);
    }
    let front = if opaque(p + IVec3::X) != opaque(p - IVec3::X) {
        if opaque(p + IVec3::X) {
            4
        } else {
            5
        }
    } else if opaque(p + IVec3::Z) && !opaque(p - IVec3::Z) {
        2
    } else {
        3
    };
    26 + u8::from(side == front)
}

// When every screen ray crosses a solid floor, the visible volume fits
// between the camera and its footprint. Avoid meshing and resubmitting
// hidden caves. A hole, transparent tile or grazing angle fails open.
fn floor_bounds(w: &World, view: Mat4, projection: Mat4) -> Option<(IVec3, IVec3)> {
    if view.y_axis.z <= 0. {
        return None;
    }
    let camera = view.inverse();
    let eye = camera.w_axis.truncate();
    let mut low = Vec2::splat(f32::INFINITY);
    let mut high = Vec2::splat(f32::NEG_INFINITY);
    for x in [-1., 1.] {
        for y in [-1., 1.] {
            let ray = camera.transform_vector3(vec3(
                x / projection.x_axis.x,
                y / projection.y_axis.y,
                -1.,
            ));
            if ray.y >= -0.05 {
                return None;
            }
            let slope = vec2(ray.x, ray.z) / -ray.y;
            low = low.min(slope);
            high = high.max(slope);
        }
    }
    let origin = vec2(eye.x, eye.z);
    let top = (eye.y - 0.1).floor() as i32;
    for y in ((top - 4).max(0)..top.min(w.height)).rev() {
        let drop = eye.y - (y + 1) as f32;
        let a = (origin + low * drop - Vec2::splat(0.001))
            .floor()
            .as_ivec2();
        let b = (origin + high * drop + Vec2::splat(0.001))
            .floor()
            .as_ivec2();
        if (b - a).max_element() > 24 {
            break;
        }
        if occlusion::solid(w, ivec3(a.x, y, a.y), ivec3(b.x, y, b.y)) {
            // Include the eye, plus a margin for geometry extending out of its cell.
            let min = ivec3(a.x, y, a.y).min(eye.floor().as_ivec3()) - ivec3(1, 0, 1);
            let max = ivec3(b.x, y, b.y).max(eye.floor().as_ivec3()) + IVec3::ONE;
            let last = ivec3(w.width, w.height, w.depth) - IVec3::ONE;
            return Some((min.max(IVec3::ZERO) / 16, max.min(last) / 16 + IVec3::ONE));
        }
    }
    None
}

fn build(w: &World, base: IVec3, mask: &mut [u32], c: &mut Builder) -> Chunk {
    let mut effects = Vec::new();
    let mut bottom_y = base.y + 16;
    let mut top_y = base.y;
    let end = (base + IVec3::splat(16)).min(ivec3(w.width, w.height, w.depth));
    let mut occupied = [0u16; 6];
    for y in base.y..end.y {
        for z in base.z..end.z {
            let start = w.index(ivec3(base.x, y, z));
            for x in base.x..end.x {
                let id = w.blocks[start + (x - base.x) as usize];
                if id == 0 {
                    continue;
                }
                let p = ivec3(x, y, z);
                let m = w.meta(p);
                if matches!(id, 50 | 51 | 62) || (matches!(id, 10 | 11) && w.get(p + IVec3::Y) == 0)
                {
                    effects.push(p);
                }
                if !cube(id as u16) {
                    bottom_y = bottom_y.min(y);
                    top_y = top_y.max(y + 1);
                    detail(w, &mut c.cutout, p, id, m, None);
                    continue;
                }
                let water = matches!(id, 8 | 9);
                let fluid = matches!(id, 8..=11);
                let level = if water { m.min(8) } else { 0 };
                for (s, n) in N.iter().enumerate() {
                    let q = p + *n;
                    let other = w.get(q);
                    let mut bottom = 0;
                    if fluid {
                        if q.y < 0 || q.x < 0 || q.z < 0 || q.x >= w.width || q.z >= w.depth {
                            continue;
                        }
                        if id / 2 == other / 2 {
                            if !water || s < 2 || level >= w.meta(q).min(8) {
                                continue;
                            }
                            bottom = 9 - w.meta(q).min(8);
                        }
                    }
                    if item::opaque(other) && !(s == 1 && matches!(id, 44 | 60)) {
                        continue;
                    }
                    if other == id && (id == 20 || (id == 44 && s >= 2)) {
                        continue;
                    }
                    bottom_y = bottom_y.min(y);
                    top_y = top_y.max(y + 1);
                    let tex = match id {
                        54 => chest(w, p, s),
                        _ => item::texture(id, s as u8, m),
                    };
                    let br = if item::emission(id) > 0 || matches!(id, 10 | 11) {
                        0xf0
                    } else {
                        w.sample_light(q)
                    };
                    let kind = match id {
                        8 | 9 => 1,
                        10 | 11 => 2,
                        44 => 3,
                        60 => 4,
                        18 | 20 => 5,
                        _ => 0,
                    };
                    let (d, v, u) = match s {
                        0 | 1 => (y, z, x),
                        2 | 3 => (z, y, x),
                        _ => (x, y, z),
                    };
                    let i = s * 4096
                        + ((d as usize & 15) << 8)
                        + ((v as usize & 15) << 4)
                        + (u as usize & 15);
                    mask[i] = 1 << 31
                        | tex as u32
                        | ((br as u32) << 8)
                        | (kind << 16)
                        | ((level as u32) << 20)
                        | ((bottom as u32) << 24);
                    occupied[s] |= 1 << (d & 15);
                }
            }
        }
    }
    for (s, &planes) in occupied.iter().enumerate() {
        let mut bits = planes;
        while bits != 0 {
            let d = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let i = s * 4096 + d * 256;
            merge(&mut mask[i..i + 256], |u, v, width, height, key| {
                let kind = (key >> 16) & 15;
                let fluid = kind == 1 || kind == 2;
                let top = match kind {
                    1 | 2 => 1. - ((key >> 20) & 15) as f32 / 9.,
                    3 => 0.5,
                    4 => 0.9375,
                    _ => 1.,
                };
                let bottom = ((key >> 24) & 15) as f32 / 9.;
                let layer = d as f32;
                let (mut lo, mut hi) = match s {
                    0 | 1 => (vec3(u, layer, v), vec3(u + width, layer + top, v + height)),
                    2 | 3 => (
                        vec3(u, v + bottom, layer),
                        vec3(u + width, v + height - 1. + top, layer + 1.),
                    ),
                    _ => (
                        vec3(layer, v + bottom, u),
                        vec3(layer + 1., v + height - 1. + top, u + width),
                    ),
                };
                let mut shift = base.as_vec3();
                if fluid {
                    shift += vec3(0.01, -0.09, 0.01);
                }
                lo += shift;
                hi += shift;
                let batch = match kind {
                    1 => &mut c.water,
                    5 => &mut c.cutout,
                    _ => &mut c.opaque,
                };
                let uv = if s < 2 {
                    vec4(0., 0., width, height)
                } else {
                    vec4(0., bottom, width, height - 1. + top)
                };
                let shade = if kind == 2 { 1. } else { LIGHT[s] };
                batch.quad(
                    face(lo, hi, s),
                    uv,
                    grey(shade),
                    tile(key as u8, (key >> 8) as u8),
                );
            });
        }
    }
    Chunk {
        opaque: gpu::Layer::upload(&mut c.opaque),
        cutout: gpu::Layer::upload(&mut c.cutout),
        water: gpu::Layer::upload(&mut c.water),
        effects,
        bottom: bottom_y,
        top: top_y,
    }
}

// A key includes texture, both light channels and shape. Never coalesce
// vertical runs of partial blocks: their gaps must remain visible.
fn merge(mask: &mut [u32], mut emit: impl FnMut(f32, f32, f32, f32, u32)) {
    for i in 0..256 {
        let key = mask[i];
        if key == 0 {
            continue;
        }
        let mut width = 1;
        while (i & 15) + width < 16 && mask[i + width] == key {
            width += 1;
        }
        let mut height = 1;
        if (key & 0x0fff0000) <= (2 << 16) {
            while i + height * 16 < 256
                && mask[i + height * 16..i + height * 16 + width]
                    .iter()
                    .all(|&v| v == key)
            {
                height += 1;
            }
        }
        for j in 0..height {
            mask[i + j * 16..i + j * 16 + width].fill(0);
        }
        emit(
            (i & 15) as f32,
            (i / 16) as f32,
            width as f32,
            height as f32,
            key,
        );
    }
}

pub(super) fn torch_offset(m: u8) -> Vec3 {
    match m {
        1 => Vec3::NEG_X,
        2 => Vec3::X,
        3 => Vec3::NEG_Z,
        4 => Vec3::Z,
        _ => Vec3::ZERO,
    }
}

fn detail(w: &World, b: &mut Batch, p: IVec3, id: u8, m: u8, crack: Option<u8>) {
    let pos = p.as_vec3();
    let tex = item::texture(id, 0, m);
    // Torches and flames are fullbright. A brown mushroom only emits level 1,
    // already included in the packed light at its cell.
    let light = if matches!(id, 50 | 51) || crack.is_some() {
        0xf0
    } else {
        w.sample_light(p)
    };
    let data = |t| tile(crack.unwrap_or(t), light);
    let center = pos + Vec3::splat(0.5);
    let mut double = |q: [Vec3; 4], t: u8| {
        b.quad(q, FULL, WHITE, data(t));
        b.quad([q[3], q[2], q[1], q[0]], FULL, WHITE, data(t));
    };
    match id {
        6 | 37..=40 => {
            for z in [-0.45, 0.45] {
                double(plane(center, vec3(0.45, 0., z), Vec3::Y * 0.5), tex);
            }
        }
        59 => {
            for v in [-0.25, 0.25] {
                let mid = center - Vec3::Y * 0.0625;
                double(plane(mid + Vec3::X * v, Vec3::Z * 0.5, Vec3::Y * 0.5), tex);
                double(plane(mid + Vec3::Z * v, Vec3::X * 0.5, Vec3::Y * 0.5), tex);
            }
        }
        50 => {
            let n = torch_offset(m);
            let start = pos + vec3(0.5, 0., 0.5) + n * 0.1 + Vec3::Y * n.length_squared() * 0.2;
            let cap = start + Vec3::Y * 0.625 + n * 0.15;
            b.quad(
                plane(cap, Vec3::X / 16., -Vec3::Z / 16.),
                vec4(7., 6., 9., 8.) / 16.,
                WHITE,
                data(tex),
            );
            for s in 2..6 {
                let mut q = face(
                    start - vec3(0.0625, 0., 0.0625),
                    start + vec3(0.0625, 1., 0.0625),
                    s,
                );
                q[1] += n * 0.4;
                q[2] += n * 0.4;
                b.quad(q, vec4(7. / 16., 0., 9. / 16., 1.), WHITE, data(tex));
            }
        }
        51 => {
            let supported = item::solid(w.get(p - IVec3::Y));
            for s in 2..6 {
                let n = N[s].as_vec3();
                let right = n.cross(Vec3::Y) * 0.5;
                let base = center - Vec3::Y * 0.5;
                let t = 31 + if s >= 4 { 16 } else { 0 };
                if supported {
                    for (bottom, top) in [(0.2, -0.3), (0.5, 0.4)] {
                        let a = base + n * bottom;
                        let c = base + n * top + Vec3::Y * 1.4;
                        double([c - right, a - right, a + right, c + right], t);
                    }
                } else if item::solid(w.get(p + N[s])) {
                    let a = base + n * 0.49;
                    let c = base + n * 0.3 + Vec3::Y * 1.4;
                    double([c - right, a - right, a + right, c + right], t);
                }
            }
            if !supported && item::solid(w.get(p + IVec3::Y)) {
                double(
                    plane(center + Vec3::Y * 0.47, Vec3::X * 0.5, Vec3::Z * 0.5),
                    31,
                );
            }
        }
        55 => {
            for (s, n) in N.iter().enumerate().skip(2) {
                if item::solid(w.get(p + *n)) {
                    let q = plane(
                        center + n.as_vec3() * 0.45,
                        Vec3::Y.cross(-n.as_vec3()) * 0.625,
                        Vec3::Y * 0.625,
                    );
                    double(q, 62 + (((p.x + p.y + p.z) & 1) as u8 ^ u8::from(s >= 4)));
                }
            }
        }
        _ => unreachable!(),
    }
}

pub(super) fn bounds(p: IVec3, id: u8, m: u8) -> (Vec3, Vec3) {
    let (a, b) = match id {
        6 => (vec3(0.1, 0., 0.1), vec3(0.9, 0.8, 0.9)),
        37..=40 => (
            vec3(0.3, 0., 0.3),
            vec3(0.7, if id >= 39 { 0.4 } else { 0.6 }, 0.7),
        ),
        44 => (Vec3::ZERO, vec3(1., 0.5, 1.)),
        50 if (1..=4).contains(&m) => {
            let c = Vec3::splat(0.5) + torch_offset(m) * 0.35;
            let r = vec3(0.15, 0.3, 0.15);
            (c - r, c + r)
        }
        50 => (vec3(0.4, 0., 0.4), vec3(0.6, 0.6, 0.6)),
        59 => (Vec3::ZERO, vec3(1., 0.25, 1.)),
        60 => (Vec3::ZERO, vec3(1., 0.9375, 1.)),
        _ => (Vec3::ZERO, Vec3::ONE),
    };
    (p.as_vec3() + a, p.as_vec3() + b)
}

pub(super) fn selection(
    b: &mut Batch,
    w: &World,
    hit: Hit,
    progress: f32,
    eye: Vec3,
    prog: &Programs,
    tex: &Texture2D,
) {
    let p = hit.pos;
    let id = w.get(p);
    if id == 0 {
        return;
    }
    let m = w.meta(p);
    let (lo, hi) = bounds(p, id, m);
    let lo = lo - Vec3::splat(0.002);
    let hi = hi + Vec3::splat(0.002);
    if progress > 0. {
        gl_use_material(&prog.cracks);
        let t = 240 + (progress * 10.).min(9.) as u8;
        if cube(id as u16) {
            for s in 0..6 {
                let height = if s < 2 { 1. } else { hi.y - lo.y - 0.004 };
                b.quad(
                    face(lo, hi, s),
                    vec4(0., 0., 1., height),
                    WHITE,
                    tile(t, 0xf0),
                );
            }
        } else {
            detail(w, b, p, id, m, Some(t));
        }
        b.flush(Some(tex));
    }
    gl_use_material(&prog.objects);
    for axis in 0..3 {
        for i in 0..4 {
            let mut a = lo;
            for j in 0..2 {
                let k = (axis + j + 1) % 3;
                if i & (1 << j) != 0 {
                    a[k] = hi[k];
                }
            }
            let mut c = a;
            c[axis] = hi[axis];
            let n = (eye - a).cross(c - a).normalize_or_zero() * (1.4 / screen_height());
            let u = n * eye.distance(a);
            let v = n * eye.distance(c);
            b.quad(
                [a - u, a + u, c + v, c - v],
                FULL,
                Color::new(0., 0., 0., 0.4),
                WHITE_LIGHT,
            );
        }
    }
    b.flush(None);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mushrooms_use_cave_light_and_respond_to_nearby_torches() {
        let mut w = World::new(16, 16, 16);
        let p = ivec3(8, 4, 8);
        let roof = w.index(ivec3(0, 8, 0));
        w.blocks[roof..roof + 256].fill(1);
        let mut batch = Batch::default();
        for (id, minimum) in [(39, 1.), (40, 0.)] {
            w.set(p, id, 0);
            w.relight();
            detail(&w, &mut batch, p, id, 0, None);
            let light = batch.meshes()[0].vertices[0].normal;
            assert_eq!((light.z, light.w), (0., minimum));
            batch.clear();
            w.set(p + IVec3::X, 50, 0);
            w.relight();
            detail(&w, &mut batch, p, id, 0, None);
            assert_eq!(batch.meshes()[0].vertices[0].normal.w, 12.);
            batch.clear();
            w.set(p + IVec3::X, 0, 0);
        }
    }

    #[test]
    fn ground_occlusion_requires_a_complete_opaque_footprint() {
        let mut w = World::new(64, 64, 64);
        for x in 16..32 {
            for z in 16..32 {
                w.set(ivec3(x, 32, z), 1, 0);
            }
        }
        let eye = vec3(24., 34.62, 24.);
        let down = Mat4::look_at_rh(eye, eye - Vec3::Y, Vec3::NEG_Z);
        let forward = Mat4::look_at_rh(eye, eye - Vec3::Z, Vec3::Y);
        let proj = Mat4::perspective_rh_gl(70f32.to_radians(), 1.6, 0.05, 128.);
        assert_eq!(
            floor_bounds(&w, down, proj),
            Some((ivec3(1, 2, 1), ivec3(2, 3, 2)))
        );
        assert_eq!(floor_bounds(&w, forward, proj), None);
        for id in [0, 18, 20, 44, 9] {
            w.set(ivec3(25, 32, 23), id, 0);
            assert_eq!(floor_bounds(&w, down, proj), None);
        }
    }
    #[test]
    fn meshing_respects_partial_shapes_and_light_seams() {
        let mut cells = [1; 256];
        cells[0] = 2;
        cells[16] = 2;
        cells[15] = 3 << 16;
        cells[31] = 3 << 16;
        let mut out = [0; 256];
        let mut steps = 0;
        merge(&mut cells, |x, y, w, h, key| {
            if key == 3 << 16 {
                assert_eq!(h, 1.);
            }
            steps += 1;
            for j in y as usize..(y + h) as usize {
                for i in x as usize..(x + w) as usize {
                    assert_eq!(out[j * 16 + i], 0);
                    out[j * 16 + i] = key;
                }
            }
        });
        assert_eq!(out[0], 2);
        assert_eq!(out[16], 2);
        assert_eq!(out[31], 3 << 16);
        assert!(out[32..].iter().all(|&v| v == 1));
        assert!(steps < 10);
    }
}
