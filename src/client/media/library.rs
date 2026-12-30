include!(concat!(env!("OUT_DIR"), "/sounds.rs"));

use super::{local, worker};
use hound::{SampleFormat, WavReader};
use lewton::inside_ogg::OggStreamReader;
use std::{
    collections::HashMap,
    env, fs,
    io::{BufReader, Cursor, Read, Seek},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

pub(super) struct Pcm {
    pub rate: u32,
    pub channels: u8,
    pub data: Vec<i16>,
}

impl Pcm {
    fn new(rate: u32, channels: u16) -> Option<Self> {
        if !(1..=2).contains(&channels) || !(4000..=192000).contains(&rate) {
            return None;
        }
        Some(Self {
            rate,
            channels: channels as u8,
            data: Vec::new(),
        })
    }

    fn mono(&mut self) {
        if self.channels == 2 {
            for i in 0..self.data.len() / 2 {
                let a = i32::from(self.data[2 * i]);
                let b = i32::from(self.data[2 * i + 1]);
                self.data[i] = ((a + b) / 2) as i16;
            }
            self.data.truncate(self.data.len() / 2);
            self.channels = 1;
        }
    }
}

// Keep music streaming in bounded chunks. A full channel backpressures the
// decoder, and dropping its receiver cancels decoding when music is disabled.
fn decode(mut source: impl Read + Seek, mut emit: impl FnMut(Pcm) -> bool) -> Option<()> {
    let mut magic = [0; 4];
    source.read_exact(&mut magic).ok()?;
    source.rewind().ok()?;
    let mut pcm;
    match &magic {
        b"OggS" => {
            let mut reader = OggStreamReader::new(source).ok()?;
            let header = &reader.ident_hdr;
            pcm = Pcm::new(header.audio_sample_rate, header.audio_channels.into())?;
            while let Some(packet) = reader.read_dec_packet_itl().ok()? {
                if reader.ident_hdr.audio_channels != pcm.channels
                    || reader.ident_hdr.audio_sample_rate != pcm.rate
                {
                    return None;
                }
                pcm.data.extend_from_slice(&packet);
                if pcm.data.len() >= 8192 && !flush(&mut pcm, &mut emit) {
                    return None;
                }
            }
        }
        b"RIFF" => {
            let mut reader = WavReader::new(source).ok()?;
            let spec = reader.spec();
            pcm = Pcm::new(spec.sample_rate, spec.channels)?;
            match spec.sample_format {
                SampleFormat::Float => {
                    for sample in reader.samples::<f32>() {
                        pcm.data.push((sample.ok()? * 32768.0) as i16);
                        if pcm.data.len() == 8192 && !flush(&mut pcm, &mut emit) {
                            return None;
                        }
                    }
                }
                SampleFormat::Int => {
                    if !(1..=32).contains(&spec.bits_per_sample) {
                        return None;
                    }
                    let shift = 32 - spec.bits_per_sample;
                    for sample in reader.samples::<i32>() {
                        pcm.data.push(((sample.ok()? << shift) >> 16) as i16);
                        if pcm.data.len() == 8192 && !flush(&mut pcm, &mut emit) {
                            return None;
                        }
                    }
                }
            }
        }
        _ => return None,
    }
    if !pcm.data.is_empty() && !emit(pcm) {
        return None;
    }
    Some(())
}

fn flush(pcm: &mut Pcm, emit: &mut impl FnMut(Pcm) -> bool) -> bool {
    emit(Pcm {
        rate: pcm.rate,
        channels: pcm.channels,
        data: std::mem::take(&mut pcm.data),
    })
}

fn files(root: &Path, depth: u8, visit: &mut impl FnMut(PathBuf)) {
    let Ok(items) = fs::read_dir(root) else {
        return;
    };
    for item in items.flatten() {
        let Ok(kind) = item.file_type() else {
            continue;
        };
        let path = item.path();
        if kind.is_dir() && depth > 0 {
            files(&path, depth - 1, visit);
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("ogg") || ext.eq_ignore_ascii_case("wav")
                })
        {
            visit(path);
        }
    }
}

#[derive(Clone)]
pub(super) enum Resource {
    File(PathBuf),
    Bundled(&'static [u8]),
}

pub(super) fn bundled_music() -> impl Iterator<Item = Resource> {
    MUSIC.iter().copied().map(Resource::Bundled)
}

pub(super) fn music_files() -> Vec<Resource> {
    let mut tracks = Vec::new();
    let root = env::var_os("INDEV_MUSIC_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("resources/music"));
    files(&root, 6, &mut |path| tracks.push(Resource::File(path)));
    if tracks.is_empty() {
        tracks.extend(bundled_music());
    }
    tracks
}

pub(super) fn music_stream(track: Resource) -> Receiver<Pcm> {
    let (send, receive) = mpsc::sync_channel(4);
    worker("music", move || {
        let emit = |pcm| send.send(pcm).is_ok();
        match track {
            Resource::File(path) => {
                if let Ok(file) = fs::File::open(path) {
                    decode(BufReader::new(file), emit);
                }
            }
            Resource::Bundled(bytes) => {
                decode(Cursor::new(bytes), emit);
            }
        }
    });
    receive
}

fn effect_name(relative: &Path) -> Option<String> {
    let base = relative.with_extension("");
    let name = base
        .to_str()?
        .trim_end_matches(|c: char| c.is_ascii_digit());
    Some(
        name.replace(std::path::MAIN_SEPARATOR, ".")
            .to_ascii_lowercase(),
    )
}

pub(super) fn effects() -> HashMap<String, Vec<Resource>> {
    let mut bank: HashMap<String, Vec<Resource>> = HashMap::new();
    for dir in ["resources/newsound", "resources/sound"] {
        let root = Path::new(dir);
        files(root, 6, &mut |path| {
            if let Some(name) = path.strip_prefix(root).ok().and_then(effect_name) {
                bank.entry(name).or_default().push(Resource::File(path));
            }
        });
    }
    // Any local pool overrides the entire corresponding stock pool, including
    // its numbered variants. Server sound names never become paths or URLs.
    for &(key, bytes) in EFFECTS {
        let pool = bank.entry(key.to_owned()).or_default();
        if !matches!(pool.first(), Some(Resource::File(_))) {
            pool.push(Resource::Bundled(bytes));
        }
    }
    bank
}

pub(super) fn effect(resource: Resource) -> Option<Pcm> {
    use std::borrow::Cow;
    let bytes = match resource {
        Resource::File(path) => Cow::Owned(local(&path, 8 << 20)?),
        Resource::Bundled(ogg) => Cow::Borrowed(ogg),
    };
    let mut sound: Option<Pcm> = None;
    decode(Cursor::new(bytes), |mut chunk| {
        chunk.mono(); // OpenAL positional attenuation requires mono buffers.
        if let Some(pcm) = sound.as_mut() {
            if pcm.data.len() + chunk.data.len() > 2_000_000 {
                return false;
            }
            pcm.data.extend_from_slice(&chunk.data);
        } else {
            sound = Some(chunk);
        }
        true
    })?;
    sound
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_bank_decodes_audible_mono_effects_and_streams_music() {
        for &(name, ogg) in EFFECTS {
            let sound = effect(Resource::Bundled(ogg)).expect(name);
            assert_eq!(sound.channels, 1, "{name}");
            assert!(sound.data.iter().any(|s| s.unsigned_abs() > 512), "{name}");
        }
        assert!(!MUSIC.is_empty());
        for track in bundled_music() {
            let stream = music_stream(track);
            let mut chunks = stream.iter();
            for _ in 0..6 {
                assert_eq!(chunks.next().expect("music stopped early").channels, 2);
            }
            assert!(chunks
                .take(120)
                .any(|pcm| pcm.data.iter().any(|s| s.unsigned_abs() > 256)));
        }
    }

    #[test]
    fn numbered_variants_share_a_pool() {
        assert_eq!(
            effect_name(Path::new("step/grass12.ogg")).as_deref(),
            Some("step.grass")
        );
        assert_eq!(
            effect_name(Path::new("mob/pigdeath.wav")).as_deref(),
            Some("mob.pigdeath")
        );
    }

    #[test]
    fn stereo_effects_preserve_signed_extremes_when_downmixed() {
        let mut pcm = Pcm {
            channels: 2,
            rate: 16000,
            data: vec![32767, 32767, -32768, -32768, 42, -42],
        };
        pcm.mono();
        assert_eq!(pcm.data, [32767, -32768, 0]);
        assert_eq!(pcm.channels, 1);
    }
}
