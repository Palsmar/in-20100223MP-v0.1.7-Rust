use std::cell::{Cell, RefCell};
use std::ops::Deref;

use macroquad::miniquad::{
    BlendFactor, BlendState, BlendValue, Equation, PipelineParams, ShaderSource,
};
use macroquad::prelude::*;

pub(super) fn rgb(c: u32) -> Color {
    Color::from_rgba((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
}

fn argb(c: u32) -> Color {
    Color {
        a: (c >> 24) as f32 / 255.0,
        ..rgb(c)
    }
}

fn texture(bytes: &[u8]) -> Texture2D {
    let t = Texture2D::from_file_with_format(bytes, None);
    t.set_filter(FilterMode::Nearest);
    t
}

// Nearest filtering alone doesn't keep samples inside an atlas tile. Clamp to
// the sprite's own texels and sample their centers, including on rotated quads.
fn atlas_material(invert: bool) -> Material {
    let blend = if invert {
        // The original crosshair inverts the framebuffer.
        BlendState::new(
            Equation::Add,
            BlendFactor::OneMinusValue(BlendValue::DestinationColor),
            BlendFactor::OneMinusValue(BlendValue::SourceColor),
        )
    } else {
        BlendState::new(
            Equation::Add,
            BlendFactor::Value(BlendValue::SourceAlpha),
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
        )
    };
    load_material(
        ShaderSource::Glsl {
            vertex: r#"#version 100
            attribute vec3 position;
            attribute vec2 texcoord;
            attribute vec4 color0;
            attribute vec4 normal;
            varying highp vec2 uv;
            varying highp vec2 texel;
            varying highp vec4 bounds;
            varying lowp vec4 color;
            uniform mat4 Model;
            uniform mat4 Projection;
            void main() {
                uv = texcoord;
                texel = normal.xy;
                vec2 first = min(texcoord, normal.zw);
                vec2 last = max(texcoord, normal.zw) - 1.0;
                bounds = vec4(first, max(first, last));
                color = color0 / 255.0;
                gl_Position = Projection * Model * vec4(position, 1.0);
            }"#,
            fragment: r#"#version 100
            varying highp vec2 uv;
            varying highp vec2 texel;
            varying highp vec4 bounds;
            varying lowp vec4 color;
            uniform sampler2D Texture;
            void main() {
                highp vec2 p = clamp(floor(uv), bounds.xy, bounds.zw);
                lowp vec4 pixel = texture2D(Texture, (p + 0.5) * texel);
                if (pixel.a == 0.0) discard;
                gl_FragColor = color * pixel;
            }"#,
        },
        MaterialParams {
            pipeline_params: PipelineParams {
                color_blend: Some(blend),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .expect("UI atlas shader")
}

pub(super) struct Art {
    pub font: PixelFont,
    pub gui: Texture2D,
    pub logo: Texture2D,
    pub icons: Texture2D,
    pub items: Texture2D,
    pub terrain: Texture2D,
    pub containers: [Texture2D; 5],
    pub skin: Option<Texture2D>,
    pub steve: Texture2D,
    pub armor: [[Texture2D; 2]; 5],
    dirt: Texture2D,
    atlas: Material,
    crosshair: Material,
    quad: RefCell<Mesh>,
}

impl Art {
    pub fn new() -> Self {
        Self {
            font: PixelFont::new(),
            gui: texture(asset!("gui/gui.png")),
            logo: texture(asset!("gui/logo.png")),
            icons: texture(asset!("gui/icons.png")),
            items: texture(asset!("gui/items.png")),
            terrain: texture(asset!("terrain.png")),
            containers: [
                texture(asset!("gui/container.png")),
                texture(asset!("gui/crafting.png")),
                texture(asset!("gui/furnace.png")),
                texture(asset!("gui/inventory.png")),
                texture(asset!("gui/allitems.png")),
            ],
            skin: None,
            steve: texture(asset!("char.png")),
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
            dirt: texture(asset!("dirt.png")),
            atlas: atlas_material(false),
            crosshair: atlas_material(true),
            quad: RefCell::new(Mesh {
                vertices: vec![Vertex::new(0., 0., 0., 0., 0., WHITE); 4],
                indices: vec![0, 1, 2, 0, 2, 3],
                texture: None,
            }),
        }
    }
}

pub(super) struct Frame<'a> {
    art: &'a Art,
    pub w: i32,
    pub h: i32,
    pub cx: i32,
    pub cy: i32,
    pub mx: i32,
    pub my: i32,
    pub left: bool,
    pub clicked: &'a Cell<bool>,
    pub time: f64,
}

impl Deref for Frame<'_> {
    type Target = Art;
    fn deref(&self) -> &Art {
        self.art
    }
}

fn ui_extent(framebuffer: Vec2) -> Vec2 {
    let minimum = vec2(320., 240.);
    let scale = (framebuffer / minimum).min_element().floor().max(1.);
    (framebuffer / scale).max(minimum)
}

impl<'a> Frame<'a> {
    pub fn begin(art: &'a Art, clicked: &'a Cell<bool>) -> Self {
        // Keep a whole number of framebuffer pixels per UI pixel. Only round
        // the layout, not the projection, to cover partial pixels at the edges.
        let (sw, sh) = macroquad::miniquad::window::screen_size();
        let framebuffer = vec2(sw, sh).max(Vec2::ONE);
        let extent = ui_extent(framebuffer);
        let w = extent.x.ceil() as i32;
        let h = extent.y.ceil() as i32;
        set_camera(&Camera2D {
            target: extent * 0.5,
            zoom: vec2(2., 2.) / extent,
            ..Default::default()
        });
        gl_use_material(&art.atlas);
        // Macroquad reports mouse positions in DPI-independent window units.
        let (x, y) = mouse_position();
        let mouse = vec2(x, y) * screen_dpi_scale() * (extent / framebuffer);
        Self {
            art,
            w,
            h,
            cx: w / 2,
            cy: h / 2,
            mx: mouse.x.floor() as i32,
            my: mouse.y.floor() as i32,
            left: is_mouse_button_pressed(MouseButton::Left),
            clicked,
            time: get_time(),
        }
    }

    pub fn over(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        self.mx >= x && self.mx < x + w && self.my >= y && self.my < y + h
    }

    pub fn rect(&self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        draw_rectangle(x as f32, y as f32, w as f32, h as f32, argb(color));
    }

    pub fn gradient(&self, x: i32, y: i32, w: i32, h: i32, top: u32, bottom: u32) {
        let mut mesh = self.quad.borrow_mut();
        mesh.texture = None;
        let t = argb(top);
        let b = argb(bottom);
        for (v, (x, y, c)) in mesh.vertices.iter_mut().zip([
            (x, y, t),
            (x + w, y, t),
            (x + w, y + h, b),
            (x, y + h, b),
        ]) {
            *v = Vertex::new(x as f32, y as f32, 0., 0., 0., c);
        }
        draw_mesh(&mesh);
    }

    pub fn quad(&self, texture: &Texture2D, points: [Vec2; 4], source: Rect, light: f32) {
        self.textured(texture, points, source, Color::new(light, light, light, 1.));
    }

    fn textured(&self, texture: &Texture2D, points: [Vec2; 4], source: Rect, color: Color) {
        let mut mesh = self.quad.borrow_mut();
        mesh.texture = Some(texture.weak_clone());
        let a = vec2(source.x, source.y);
        let b = vec2(source.x + source.w, source.y + source.h);
        let uv = [a, vec2(b.x, a.y), b, vec2(a.x, b.y)];
        let texel = texture.size().recip();
        for (i, v) in mesh.vertices.iter_mut().enumerate() {
            *v = Vertex::new2(points[i].extend(0.), uv[i], color);
            // Give every vertex the opposite corner too, so both triangles
            // produce identical limits even for mirrored skin parts.
            let opposite = uv[i ^ 2];
            v.normal = vec4(texel.x, texel.y, opposite.x, opposite.y);
        }
        draw_mesh(&mesh);
    }

    pub fn sprite(&self, t: &Texture2D, pos: Vec2, size: Vec2, source: Rect, color: Color) {
        let end = pos + size;
        let points = [pos, vec2(end.x, pos.y), end, vec2(pos.x, end.y)];
        self.textured(t, points, source, color);
    }

    pub fn background(&self) {
        let tile = self.dirt.size();
        let source = Rect::new(0., 0., tile.x, tile.y);
        for y in (0..self.h).step_by(32) {
            for x in (0..self.w).step_by(32) {
                self.sprite(
                    &self.dirt,
                    vec2(x as f32, y as f32),
                    Vec2::splat(32.),
                    source,
                    rgb(0x404040),
                );
            }
        }
    }

    pub fn blit(&self, t: &Texture2D, x: i32, y: i32, u: i32, v: i32, w: i32, h: i32) {
        self.sprite(
            t,
            vec2(x as f32, y as f32),
            vec2(w as f32, h as f32),
            Rect::new(u as f32, v as f32, w as f32, h as f32),
            WHITE,
        );
    }

    pub fn crosshair(&self) {
        gl_use_material(&self.crosshair);
        self.blit(&self.icons, self.cx - 7, self.cy - 7, 0, 0, 16, 16);
        gl_use_material(&self.atlas);
    }

    fn draw_text(&self, s: &str, mut x: i32, y: i32, base: u32, shadow: bool) {
        for (_, ch, color) in glyphs(s, base) {
            if ch != ' ' {
                let c = if ch.is_ascii() { ch as u8 } else { b'?' };
                self.sprite(
                    &self.font.texture,
                    vec2(x as f32, y as f32),
                    Vec2::splat(8.),
                    glyph_rect(c),
                    rgb(if shadow { dim(color) } else { color }),
                );
            }
            x += self.font.advance(ch);
        }
    }

    pub fn label(&self, s: &str, x: i32, y: i32, c: u32) {
        self.draw_text(s, x, y, c, false);
    }

    pub fn text(&self, s: &str, x: i32, y: i32, c: u32) {
        self.draw_text(s, x + 1, y + 1, c, true);
        self.label(s, x, y, c);
    }

    pub fn center(&self, s: &str, x: i32, y: i32, c: u32) {
        self.text(s, x - self.font.width(s) / 2, y, c);
    }

    pub fn right(&self, s: &str, y: i32, c: u32) {
        self.text(s, self.w - self.font.width(s) - 2, y, c);
    }

    pub fn heading(&self, s: &str, y: i32) {
        self.center(s, self.cx, y, 0xffffff);
    }

    pub fn transformed(&self, s: &str, origin: Vec2, scale: f32, angle: f32, color: u32) {
        let axis = Vec2::from_angle(angle) * scale;
        let down = vec2(-axis.y, axis.x);
        let right = axis * 8.;
        let bottom = down * 8.;
        let start = origin - axis * (self.font.width(s) / 2) as f32;
        for shadow in [true, false] {
            let mut cursor = if shadow { start + axis + down } else { start };
            let color = rgb(if shadow { dim(color) } else { color });
            for ch in s.bytes() {
                if ch != b' ' {
                    self.textured(
                        &self.font.texture,
                        [
                            cursor,
                            cursor + right,
                            cursor + right + bottom,
                            cursor + bottom,
                        ],
                        glyph_rect(ch),
                        color,
                    );
                }
                cursor += axis * self.font.advance(ch as char) as f32;
            }
        }
    }
}

pub(crate) struct PixelFont {
    pub(crate) texture: Texture2D,
    advances: [u8; 128],
}

fn glyph_rect(ch: u8) -> Rect {
    Rect::new((ch % 16 * 8) as f32, (ch / 16 * 8) as f32, 8., 8.)
}
fn dim(c: u32) -> u32 {
    (c & 0xfcfcfc) >> 2
}

pub(crate) fn glyphs(s: &str, base: u32) -> impl Iterator<Item = (usize, char, u32)> + '_ {
    let mut chars = s.char_indices().peekable();
    let mut color = base;
    std::iter::from_fn(move || {
        let (offset, mut ch) = chars.next()?;
        while ch == '&' {
            let Some(n) = chars.peek().and_then(|(_, c)| c.to_digit(16)) else {
                break;
            };
            chars.next();
            let extra = (n & 8) << 3;
            color = (((n >> 2 & 1) * 191 + extra) << 16)
                | (((n >> 1 & 1) * 191 + extra) << 8)
                | ((n & 1) * 191 + extra);
            ch = chars.next()?.1;
        }
        Some((offset, ch, color))
    })
}

impl PixelFont {
    fn new() -> Self {
        let image =
            Image::from_file_with_format(asset!("default.png"), None).expect("default pixel font");
        let advances = std::array::from_fn(|i| {
            if i == 32 {
                return 4;
            }
            let start = (i % 16) * 8 + (i / 16) * 8 * image.width();
            for x in 0..8 {
                if (0..8).all(|y| image.get_image_data()[start + x + y * image.width()][2] <= 128) {
                    return (x + 1) as u8;
                }
            }
            8
        });
        let texture = Texture2D::from_image(&image);
        texture.set_filter(FilterMode::Nearest);
        Self { texture, advances }
    }

    pub fn advance(&self, ch: char) -> i32 {
        self.advances[if ch.is_ascii() {
            ch as usize
        } else {
            b'?' as usize
        }] as i32
    }

    pub fn width(&self, s: &str) -> i32 {
        glyphs(s, 0).map(|(_, ch, _)| self.advance(ch)).sum()
    }

    pub fn fit<'a>(&self, s: &'a str, limit: i32) -> &'a str {
        let mut x = 0;
        for (i, ch, _) in glyphs(s, 0) {
            x += self.advance(ch);
            if x > limit {
                return &s[..i];
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_framebuffers_preserve_integer_pixel_scale_without_exposing_edges() {
        let framebuffer = vec2(1366., 769.);
        let extent = ui_extent(framebuffer);
        assert!((extent * 3. - framebuffer).abs().max_element() < 0.001);
        assert_eq!(extent.ceil(), vec2(456., 257.));
        assert_eq!(ui_extent(vec2(280., 195.)), vec2(320., 240.));
    }
}
