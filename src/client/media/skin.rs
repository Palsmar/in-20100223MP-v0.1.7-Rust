#[cfg_attr(not(target_arch = "wasm32"), path = "skin/native.rs")]
#[cfg_attr(target_arch = "wasm32", path = "skin/web.rs")]
mod source;

use base64::{engine::general_purpose::STANDARD, Engine};
use macroquad::prelude::{get_time, FilterMode, Image, Texture2D};
use serde_json::Value;
use std::{collections::HashMap, time::Duration};

const SKIN_BYTES: usize = 64 * 32 * 4;
const PNG_LIMIT: usize = 256 * 1024;
const REFRESH: Duration = Duration::from_secs(24 * 3600);

struct Entry {
    texture: Option<Texture2D>,
    retry: Option<f64>,
    used: f64,
}

pub(super) struct Skins {
    textures: HashMap<String, Entry>,
    source: source::Source,
}

impl Skins {
    pub fn new() -> Self {
        Self {
            textures: HashMap::new(),
            source: source::Source::new(),
        }
    }

    // Poll once per frame, even when a player has left the camera's view.
    pub fn update(&mut self) {
        while let Some((key, pixels)) = self.source.poll() {
            if let Some(entry) = self.textures.get_mut(&key) {
                let delay = if let Some(bytes) = pixels {
                    let t = Texture2D::from_rgba8(64, 32, &bytes);
                    t.set_filter(FilterMode::Nearest);
                    entry.texture = Some(t);
                    REFRESH
                } else {
                    // Keep the last working texture on a failed refresh.
                    Duration::from_secs(300)
                };
                entry.retry = Some(get_time() + delay.as_secs_f64());
            }
        }
    }

    pub fn get(&mut self, name: &str) -> Option<Texture2D> {
        let now = get_time();
        if let Some(entry) = self.textures.get_mut(name) {
            entry.used = now;
            if entry.retry.is_some_and(|t| t <= now) && self.source.request(name) {
                entry.retry = None;
            }
            return entry.texture.clone();
        }
        if !valid_name(name) || !self.source.request(name) {
            return None;
        }
        if self.textures.len() >= 256 {
            let oldest = self
                .textures
                .iter()
                .filter(|(_, e)| e.retry.is_some())
                .min_by(|(_, a), (_, b)| a.used.total_cmp(&b.used))
                .map(|(key, _)| key.clone());
            if let Some(key) = oldest {
                self.textures.remove(&key);
            }
        }
        self.textures.insert(
            name.into(),
            Entry {
                texture: None,
                retry: None,
                used: now,
            },
        );
        None
    }
}

fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'+'))
}

fn profile_skin(profile: &Value) -> Option<(String, bool)> {
    let property = profile["properties"]
        .as_array()?
        .iter()
        .find(|p| p["name"] == "textures")?;
    let decoded = STANDARD.decode(property["value"].as_str()?).ok()?;
    let textures: Value = serde_json::from_slice(&decoded).ok()?;
    let skin = &textures["textures"]["SKIN"];
    let hash = texture_hash(skin["url"].as_str()?)?;
    Some((
        format!("https://textures.minecraft.net/texture/{hash}"),
        skin["metadata"]["model"] == "slim",
    ))
}

fn texture_hash(url: &str) -> Option<&str> {
    let hash = url
        .strip_prefix("https://textures.minecraft.net/texture/")
        .or_else(|| url.strip_prefix("http://textures.minecraft.net/texture/"))?;
    ((32..=64).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hash)
}

fn decode(png: &[u8], slim: bool) -> Option<Vec<u8>> {
    if png.len() > PNG_LIMIT
        || !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0@\0\0\0")
        || !matches!(png.get(23), Some(32 | 64))
    {
        return None;
    }
    let image = Image::from_file_with_format(png, None).ok()?;
    Some(convert(image.bytes, slim))
}

// SkinUtils for in-0206 through in-0223, followed by HttpTextureProcessor.
// This client mirrors the right limbs and renders the hat separately.
fn convert(mut pixels: Vec<u8>, slim: bool) -> Vec<u8> {
    if pixels.len() == 2 * SKIN_BYTES {
        for y in 0..16 {
            for x in 0..56 {
                let src = ((32 + y) * 64 + x) * 4;
                if pixels[src + 3] != 0 {
                    pixels.copy_within(src..src + 4, src - 16 * 64 * 4);
                }
            }
        }
        pixels.truncate(SKIN_BYTES);
    }
    if slim {
        for y in 16..32 {
            let row = y * 64 * 4;
            let mut shift = |x: usize, n: usize| {
                let src = row + x * 4;
                pixels.copy_within(src..src + n * 4, src + 4);
            };
            shift(47, if y < 20 { 3 } else { 7 });
            shift(46, 1);
            if y < 20 {
                shift(50, 1);
            } else {
                shift(52, 3);
            }
        }
    }
    for (x, y, w, h) in [
        (16, 0, 8, 8),
        (48, 0, 8, 8),
        (8, 16, 4, 4),
        (48, 16, 4, 4),
        (28, 16, 8, 4),
    ] {
        for row in 0..h / 2 {
            let a = ((y + row) * 64 + x) * 4;
            let b = ((y + h - row - 1) * 64 + x) * 4;
            let (top, bottom) = pixels.split_at_mut(b);
            top[a..a + w * 4].swap_with_slice(&mut bottom[..w * 4]);
        }
    }
    let opaque = pixels
        .chunks_exact(64 * 4)
        .all(|row| row[32 * 4 + 3..].iter().step_by(4).all(|&a| a >= 128));
    for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
        if i >= 16 * 64 || i % 64 < 32 {
            p[3] = 255;
        } else if opaque {
            p[3] = 0;
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_overlay_and_slim_arm_survive_legacy_crop() {
        let mut png = vec![0; SKIN_BYTES * 2];
        let pixel = |x: usize, y: usize| (y * 64 + x) * 4;
        png[pixel(46, 36)..pixel(47, 36)].copy_from_slice(&[42, 7, 9, 255]);
        png[pixel(28, 16)] = 81;
        png[pixel(40, 8) + 3] = 160;
        let out = convert(png, true);
        assert_eq!(&out[pixel(47, 20)..pixel(48, 20)], &[42, 7, 9, 255]);
        assert_eq!(out[pixel(28, 19)], 81);
        assert_eq!(out[pixel(40, 8) + 3], 160);
        assert_eq!(out.len(), SKIN_BYTES);
    }

    #[test]
    fn legacy_no_alpha_does_not_cover_face() {
        let out = convert(vec![255; SKIN_BYTES], false);
        assert_eq!(out[(8 * 64 + 40) * 4 + 3], 0);
        assert_eq!(out[(24 * 64 + 40) * 4 + 3], 255);
    }

    #[test]
    fn profile_preserves_slim_model_and_upgrades_legacy_texture_links() {
        let hash = "0123456789abcdef".repeat(4);
        let skin = serde_json::json!({
            "url": format!("http://textures.minecraft.net/texture/{hash}"),
            "metadata": {"model": "slim"}
        });
        let value = STANDARD.encode(serde_json::json!({"textures": {"SKIN": skin}}).to_string());
        let profile = serde_json::json!({"properties": [
            {"name": "other"}, {"name": "textures", "value": value}
        ]});
        assert_eq!(
            profile_skin(&profile),
            Some((
                format!("https://textures.minecraft.net/texture/{hash}"),
                true
            ))
        );
    }

    #[test]
    fn profiles_cannot_choose_arbitrary_files_or_hosts() {
        assert!(!valid_name("../a"));
        assert!(!valid_name("a?b"));
        assert!(texture_hash("http://textures.minecraft.net@example.org/texture/aaa").is_none());
        assert!(texture_hash("https://textures.minecraft.net/texture/../../etc/passwd").is_none());
    }
}
