use super::terrain::{Chunk, Terrain};
use super::*;
use macroquad::miniquad::{
    BlendFactor, BlendState, BufferId, BufferLayout, BufferSource, BufferType, BufferUsage,
    Equation, PassAction, Pipeline, RenderingBackend, ShaderId, ShaderMeta, TextureId,
    UniformBlockLayout, UniformsSource, VertexAttribute, VertexFormat,
};

// Only the render thread creates, draws or drops these resources. Keep the
// backend borrow local: Macroquad calls can also borrow its global context.
fn with_gl<T>(f: impl FnOnce(InternalGlContext<'_>) -> T) -> T {
    f(unsafe { get_internal_gl() })
}

struct Page {
    vertices: BufferId,
    indices: BufferId,
    count: i32,
}

#[derive(Default)]
pub(super) struct Layer(Box<[Page]>);

impl Layer {
    pub(super) fn upload(batch: &mut Batch) -> Self {
        if batch.meshes().is_empty() {
            return Self::default();
        }
        let pages = with_gl(|gl| {
            let ctx = gl.quad_context;
            batch
                .meshes()
                .iter()
                .map(|mesh| Page {
                    vertices: ctx.new_buffer(
                        BufferType::VertexBuffer,
                        BufferUsage::Immutable,
                        BufferSource::slice(&mesh.vertices),
                    ),
                    indices: ctx.new_buffer(
                        BufferType::IndexBuffer,
                        BufferUsage::Immutable,
                        BufferSource::slice(&mesh.indices),
                    ),
                    count: mesh.indices.len() as i32,
                })
                .collect()
        });
        batch.clear();
        Self(pages)
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            with_gl(|gl| {
                for page in &self.0 {
                    gl.quad_context.delete_buffer(page.vertices);
                    gl.quad_context.delete_buffer(page.indices);
                }
            });
        }
    }
}

pub(super) struct Pipelines {
    solid: ShaderId,
    alpha: ShaderId,
    opaque: Pipeline,
    cutout: Pipeline,
    depth: Pipeline,
    water: Pipeline,
}

// Match the uniform layout below and Macroquad's Vertex layout so the same
// scene shaders and CPU batch can serve both cached and dynamic geometry.
#[repr(C)]
struct Uniforms {
    projection: Mat4,
    model: Mat4,
    fog: Vec4,
    scene: Vec4,
}

impl Pipelines {
    pub(super) fn new() -> Self {
        with_gl(|gl| {
            let ctx = gl.quad_context;
            let mut shader = |fragment| {
                ctx.new_shader(
                    ShaderSource::Glsl {
                        vertex: VS,
                        fragment,
                    },
                    ShaderMeta {
                        images: vec!["Texture".into()],
                        uniforms: UniformBlockLayout {
                            uniforms: vec![
                                UniformDesc::new("Projection", UniformType::Mat4),
                                UniformDesc::new("Model", UniformType::Mat4),
                                UniformDesc::new("Fog", UniformType::Float4),
                                UniformDesc::new("Scene", UniformType::Float4),
                            ],
                        },
                    },
                )
                .expect("Indev terrain shader")
            };
            let solid = shader(SOLID_FS);
            let alpha = shader(FS);
            let mut pipeline = |shader, cull, blend| {
                ctx.new_pipeline(
                    &[BufferLayout::default()],
                    &[
                        VertexAttribute::new("position", VertexFormat::Float3),
                        VertexAttribute::new("texcoord", VertexFormat::Float2),
                        VertexAttribute::new("color0", VertexFormat::Byte4),
                        VertexAttribute::new("normal", VertexFormat::Float4),
                    ],
                    shader,
                    pipeline_params(true, cull, blend),
                )
            };
            let preserve = BlendState::new(Equation::Add, BlendFactor::Zero, BlendFactor::One);
            Self {
                solid,
                alpha,
                opaque: pipeline(solid, true, None),
                cutout: pipeline(alpha, true, None),
                depth: pipeline(alpha, false, Some(preserve)),
                water: pipeline(alpha, false, Some(alpha_blend())),
            }
        })
    }
}

impl Drop for Pipelines {
    fn drop(&mut self) {
        with_gl(|gl| {
            for pipeline in [self.opaque, self.cutout, self.depth, self.water] {
                gl.quad_context.delete_pipeline(pipeline);
            }
            gl.quad_context.delete_shader(self.solid);
            gl.quad_context.delete_shader(self.alpha);
        });
    }
}

pub(super) struct TerrainView<'a> {
    terrain: &'a Terrain,
    texture: TextureId,
    uniforms: Uniforms,
}

impl<'a> TerrainView<'a> {
    pub(super) fn new(
        terrain: &'a Terrain,
        texture: &Texture2D,
        projection: Mat4,
        fog: Vec4,
        scene: Vec4,
    ) -> Self {
        Self {
            terrain,
            texture: texture.raw_miniquad_id(),
            uniforms: Uniforms {
                projection,
                model: Mat4::IDENTITY,
                fog,
                scene,
            },
        }
    }

    pub(super) fn draw_land(&self, pipelines: &Pipelines) {
        self.pass(|ctx| {
            // Fill depth front-to-back before alpha-testing foliage.
            self.draw(ctx, pipelines.opaque, |c| &c.opaque);
            self.draw(ctx, pipelines.cutout, |c| &c.cutout);
        });
    }

    pub(super) fn draw_water(&self, pipelines: &Pipelines) {
        if self.terrain.visible_chunks().any(|c| !c.water.0.is_empty()) {
            self.pass(|ctx| {
                self.draw(ctx, pipelines.depth, |c| &c.water);
                self.draw(ctx, pipelines.water, |c| &c.water);
            });
        }
    }

    fn pass(&self, draw: impl FnOnce(&mut dyn RenderingBackend)) {
        // Finish queued Macroquad draws first. Resume the current eye's
        // framebuffer without clearing the color or depth it already holds.
        with_gl(|mut gl| gl.flush());
        with_gl(|gl| {
            let ctx = gl.quad_context;
            ctx.begin_pass(gl.quad_gl.get_active_render_pass(), PassAction::Nothing);
            draw(ctx);
            ctx.end_render_pass();
        });
    }

    fn draw(
        &self,
        ctx: &mut dyn RenderingBackend,
        pipeline: Pipeline,
        layer: impl Fn(&Chunk) -> &Layer,
    ) {
        ctx.apply_pipeline(&pipeline);
        ctx.apply_uniforms(UniformsSource::table(&self.uniforms));
        for chunk in self.terrain.visible_chunks() {
            for page in &layer(chunk).0 {
                ctx.apply_bindings_from_slice(&[page.vertices], page.indices, &[self.texture]);
                ctx.draw(0, page.count, 1);
            }
        }
    }
}
