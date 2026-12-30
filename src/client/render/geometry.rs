use super::*;
use macroquad::miniquad::{BlendFactor, BlendState, BlendValue, CullFace, Equation};

// Quads are always TL, BL, BR, TR when seen from the outside.
pub(super) const N: [IVec3; 6] = [
    IVec3::NEG_Y,
    IVec3::Y,
    IVec3::NEG_Z,
    IVec3::Z,
    IVec3::NEG_X,
    IVec3::X,
];
pub(super) const LIGHT: [f32; 6] = [0.5, 1., 0.8, 0.8, 0.6, 0.6];
pub(super) const FULL: Vec4 = Vec4::new(0., 0., 1., 1.);
pub(super) const WHITE_LIGHT: Vec4 = Vec4::new(-1., -1., 0., 15.);
// Like WHITE_LIGHT, but mix in the untextured red damage pass after sampling.
pub(super) const HURT_LIGHT: Vec4 = Vec4::new(-2., -1., 0., 15.);

pub(super) fn face(lo: Vec3, hi: Vec3, side: usize) -> [Vec3; 4] {
    let (a, b, c) = (lo.x, lo.y, lo.z);
    let (x, y, z) = (hi.x, hi.y, hi.z);
    match side {
        0 => [vec3(x, b, c), vec3(x, b, z), vec3(a, b, z), lo],
        1 => [vec3(a, y, c), vec3(a, y, z), hi, vec3(x, y, c)],
        2 => [vec3(x, y, c), vec3(x, b, c), lo, vec3(a, y, c)],
        3 => [vec3(a, y, z), vec3(a, b, z), vec3(x, b, z), hi],
        4 => [vec3(a, y, c), lo, vec3(a, b, z), vec3(a, y, z)],
        _ => [hi, vec3(x, b, z), vec3(x, b, c), vec3(x, y, c)],
    }
}

pub(super) fn plane(center: Vec3, right: Vec3, up: Vec3) -> [Vec3; 4] {
    [
        center - right + up,
        center - right - up,
        center + right - up,
        center + right + up,
    ]
}

pub(super) fn grey(b: f32) -> Color {
    Color::new(b, b, b, 1.)
}
pub(super) fn tile(id: u8, light: u8) -> Vec4 {
    vec4(
        (id & 15) as f32,
        (id >> 4) as f32,
        (light & 15) as f32,
        (light >> 4) as f32,
    )
}

#[derive(Default)]
pub(super) struct Batch {
    pages: Vec<Mesh>,
    used: usize,
}

impl Batch {
    pub fn quad(&mut self, p: [Vec3; 4], uv: Vec4, color: Color, data: Vec4) {
        // Leave one quad free: macroquad treats equality as a batch overflow.
        if self.used == 0 || self.pages[self.used - 1].vertices.len() >= 16380 {
            if self.pages.len() == self.used {
                self.pages.push(Mesh {
                    vertices: Vec::new(),
                    indices: Vec::new(),
                    texture: None,
                });
            }
            self.used += 1;
        }
        let mesh = &mut self.pages[self.used - 1];
        let i = mesh.vertices.len() as u16;
        let color = color.into();
        let t = [
            vec2(uv.x, uv.y),
            vec2(uv.x, uv.w),
            vec2(uv.z, uv.w),
            vec2(uv.z, uv.y),
        ];
        mesh.vertices.extend((0..4).map(|k| Vertex {
            position: p[k],
            uv: t[k],
            color,
            normal: data,
        }));
        mesh.indices
            .extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    pub fn draw(&mut self, texture: Option<&Texture2D>) {
        for mesh in &mut self.pages[..self.used] {
            if mesh.texture.as_ref() != texture {
                mesh.texture = texture.cloned();
            }
            draw_mesh(mesh);
        }
    }
    pub fn flush(&mut self, texture: Option<&Texture2D>) {
        self.draw(texture);
        self.clear();
    }
    pub(super) fn meshes(&self) -> &[Mesh] {
        &self.pages[..self.used]
    }
    pub(super) fn clear(&mut self) {
        for mesh in &mut self.pages[..self.used] {
            mesh.vertices.clear();
            mesh.indices.clear();
        }
        self.used = 0;
    }
    pub fn tint(&mut self, color: Color) {
        for mesh in &mut self.pages[..self.used] {
            for vertex in &mut mesh.vertices {
                vertex.color = color.into();
            }
        }
    }
}

pub(super) struct View(pub Mat4, pub Option<RenderPass>);
impl Camera for View {
    fn matrix(&self) -> Mat4 {
        self.0
    }
    fn depth_enabled(&self) -> bool {
        true
    }
    fn render_pass(&self) -> Option<RenderPass> {
        self.1.clone()
    }
    fn viewport(&self) -> Option<(i32, i32, i32, i32)> {
        None
    }
}

pub(super) struct Frustum([Vec4; 6]);
impl Frustum {
    pub fn new(view: Mat4) -> Self {
        let m = view.transpose();
        Self([
            m.w_axis + m.x_axis,
            m.w_axis - m.x_axis,
            m.w_axis + m.y_axis,
            m.w_axis - m.y_axis,
            m.w_axis + m.z_axis,
            m.w_axis - m.z_axis,
        ])
    }
    pub fn visible(&self, center: Vec3, radius: f32) -> bool {
        self.0.iter().all(|p| {
            let n = p.truncate();
            n.dot(center) + p.w + radius * n.abs().element_sum() >= 0.
        })
    }
}

// Atlas coordinates travel separately from repeating, local UVs. Merged
// terrain rectangles can thus repeat a 16x16 tile without sampling neighbors.
pub(super) const VS: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
attribute vec4 normal;
uniform mat4 Projection;
uniform mat4 Model;
uniform vec4 Scene;
varying highp vec2 uv;
varying highp vec2 atlas;
varying lowp vec4 tint;
void main() {
    gl_Position=Projection*Model*vec4(position,1.0);
    if(Scene.z > 0.5) gl_Position.z = gl_Position.z * 0.04 - gl_Position.w * 0.95;
    float level = max(normal.z - 15.0 + Scene.x, normal.w)/15.0;
    float brightness = level/(4.0-3.0*level)*0.95 + 0.05;
    tint=color0/255.0;
    tint.rgb *= brightness;
    uv=texcoord;
    atlas=normal.xy;
}"#;
macro_rules! fragment_shader {
    ($alpha_test:literal) => {
        concat!(
            r#"#version 100
precision highp float;
uniform sampler2D Texture;
uniform vec4 Fog;
uniform vec4 Scene;
varying highp vec2 uv;
varying highp vec2 atlas;
varying lowp vec4 tint;
void main() {
    vec2 coord=fract(uv);
    if(atlas.x >= -0.5) coord=(atlas+clamp(coord,0.001,0.999))*(1.0/16.0);
    vec4 c=texture2D(Texture,coord)*tint;
    if(atlas.x < -1.5) c.rgb=mix(c.rgb,vec3(tint.r,0.0,0.0),0.4);
    "#,
            $alpha_test,
            r#"
    if(Fog.w != 0.0) {
        float depth = 1.0 / gl_FragCoord.w;
        float v = Fog.w < 0.0 ? exp(Fog.w*depth) : clamp((1.0-depth/Fog.w)/0.75,0.0,1.0);
        c.rgb=mix(Fog.rgb,c.rgb,v);
    }
    if(Scene.y < -0.5) c.rgb=vec3(dot(c.rgb,vec3(0.30,0.59,0.11)),0.0,0.0);
    if(Scene.y > 0.5) c.rgb=vec3(0.0,0.3*c.r+0.7*c.g,0.3*c.r+0.7*c.b);
    gl_FragColor=c;
}"#
        )
    };
}
pub(super) const FS: &str = fragment_shader!("if(c.a < 0.024) discard;");
pub(super) const SOLID_FS: &str = fragment_shader!("");

pub(super) fn alpha_blend() -> BlendState {
    BlendState::new(
        Equation::Add,
        BlendFactor::Value(BlendValue::SourceAlpha),
        BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
    )
}

pub(super) fn pipeline_params(
    depth: bool,
    cull: bool,
    blend: Option<BlendState>,
) -> PipelineParams {
    PipelineParams {
        depth_write: depth,
        depth_test: if depth {
            Comparison::LessOrEqual
        } else {
            Comparison::Always
        },
        cull_face: if cull {
            CullFace::Back
        } else {
            CullFace::Nothing
        },
        color_blend: blend,
        ..Default::default()
    }
}

// Programs belong to the graphics context, not a particular world. Macroquad
// releases its material slots on drop but retains the underlying GL programs.
pub struct Programs {
    pub(super) terrain: gpu::Pipelines,
    pub(super) objects: Material,
    pub(super) sky: Material,
    pub(super) additive: Material,
    pub(super) cracks: Material,
    pub(super) overlay: Material,
}
impl Programs {
    pub fn new() -> Self {
        use BlendFactor::*;
        use BlendValue::*;
        let alpha = alpha_blend();
        let add = BlendState::new(Equation::Add, One, One);
        let multiply = BlendState::new(Equation::Add, Value(DestinationColor), Value(SourceColor));
        let program = |depth, cull, blend| {
            load_material(
                ShaderSource::Glsl {
                    vertex: VS,
                    fragment: FS,
                },
                MaterialParams {
                    pipeline_params: pipeline_params(depth, cull, blend),
                    uniforms: vec![
                        UniformDesc::new("Fog", UniformType::Float4),
                        UniformDesc::new("Scene", UniformType::Float4),
                    ],
                    ..Default::default()
                },
            )
            .expect("Indev scene shader")
        };
        Self {
            terrain: gpu::Pipelines::new(),
            objects: program(true, false, Some(alpha)),
            sky: program(false, false, None),
            additive: program(false, false, Some(add)),
            cracks: program(true, true, Some(multiply)),
            overlay: program(false, false, Some(alpha)),
        }
    }
    pub(super) fn configure(&self, fog: Vec4, scene: Vec4) {
        for m in [
            &self.objects,
            &self.sky,
            &self.additive,
            &self.cracks,
            &self.overlay,
        ] {
            let use_fog = m != &self.additive && m != &self.overlay && m != &self.cracks;
            m.set_uniform("Fog", if use_fog { fog } else { Vec4::ZERO });
            m.set_uniform("Scene", scene);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_face_windings_are_outward() {
        for (i, n) in N.iter().enumerate() {
            let [a, b, c, d] = face(Vec3::ZERO, Vec3::ONE, i);
            assert_eq!((b - a).cross(c - a), n.as_vec3());
            assert_eq!((c - a).cross(d - a), n.as_vec3());
            assert_eq!((a + c) - Vec3::ONE, n.as_vec3());
        }
    }
    #[test]
    fn frustum_retains_partly_visible_chunks() {
        let f = Frustum::new(Mat4::perspective_rh_gl(PI * 0.5, 1., 0.05, 64.));
        assert!(f.visible(vec3(16., 0., -10.), 8.));
        assert!(!f.visible(vec3(32., 0., -10.), 8.));
        assert!(!f.visible(vec3(0., 0., 16.), 8.));
        assert!(f.visible(vec3(0., 0., -65.), 8.));
        assert!(!f.visible(vec3(0., 0., -80.), 8.));
    }
}
