#[path = "media/audio.rs"]
mod audio;
#[path = "media/library.rs"]
mod library;
#[path = "media/openal.rs"]
mod openal;
#[path = "media/skin.rs"]
mod skin;

use glam::Vec3;
use macroquad::prelude::Texture2D;
use std::{
    env, fs,
    io::Read,
    path::Path,
    sync::{mpsc, Arc, OnceLock},
    thread,
};

pub struct Media {
    skins: skin::Skins,
    output: mpsc::SyncSender<audio::Command>,
    listener: Option<audio::Listener>,
    devices: Arc<OnceLock<Vec<String>>>,
    mic: mpsc::Sender<Option<openal::Capture>>,
    recording: Option<mpsc::Receiver<Box<[i16; 512]>>>,
    device: usize,
    gain: f32,
    loopback: bool,
}

impl Media {
    pub fn new() -> Self {
        let online = env::var_os("INDEV_OFFLINE").is_none();
        let (output, commands) = mpsc::sync_channel(128);
        worker("sound", move || audio::run(commands));
        let devices = Arc::new(OnceLock::new());
        let list = devices.clone();
        let (mic, control) = mpsc::channel();
        worker("microphone", move || openal::capture(control, &list));
        Self {
            skins: skin::Skins::new(online),
            output,
            listener: None,
            devices,
            mic,
            recording: None,
            device: 0,
            gain: 1.0,
            loopback: false,
        }
    }

    pub fn skin(&mut self, name: &str) -> Option<Texture2D> {
        self.skins.get(name)
    }

    pub fn update(&mut self, eye: Vec3, look: Vec3, sound: bool, music: bool) {
        let state = audio::Listener {
            eye,
            look,
            sound,
            music,
        };
        if self.listener != Some(state)
            && self.output.try_send(audio::Command::Listen(state)).is_ok()
        {
            self.listener = Some(state);
        }
    }

    pub fn sound(&mut self, name: &str, pos: Option<Vec3>, volume: f32, pitch: f32) {
        if !self.listener.is_some_and(|s| s.sound) || volume <= 0.0 || name.len() > 128 {
            return;
        }
        let _ = self.output.try_send(audio::Command::Effect(
            name.to_owned(),
            audio::Effect { pos, volume, pitch },
        ));
    }

    pub fn voice_from(&mut self, id: i32, data: &[u8], pos: Vec3, volume: f32) {
        if !self.listener.is_some_and(|s| s.sound) || volume <= 0.0 || data.len() != 1024 {
            return;
        }
        let samples = data
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]))
            .collect();
        let _ = self
            .output
            .try_send(audio::Command::Voice(id, samples, Some(pos), volume));
    }

    pub fn microphones(&self) -> &[String] {
        self.devices.get().map(Vec::as_slice).unwrap_or_default()
    }

    pub fn configure_mic(&mut self, device: usize, gain: f32, loopback: bool) {
        if self.device != device {
            self.capture(false);
            self.device = device;
        }
        self.gain = gain.clamp(0.0, 1.0) * 10.0;
        self.loopback = loopback;
    }

    pub fn capture(&mut self, enabled: bool) -> Option<Vec<u8>> {
        if !enabled {
            if self.recording.take().is_some() {
                let _ = self.mic.send(None);
            }
            return None;
        }
        if self.recording.is_none() {
            let (send, receive) = mpsc::sync_channel(4);
            self.mic
                .send(Some(openal::Capture {
                    device: self.device,
                    send,
                }))
                .ok()?;
            self.recording = Some(receive);
        }
        let mut frame = self.recording.as_ref()?.try_recv().ok()?;
        // Amplify signed samples, not their two independent bytes. Rust's float
        // to integer cast saturates instead of wrapping loud sounds around.
        for sample in frame.iter_mut() {
            *sample = (f32::from(*sample) * self.gain) as i16;
        }
        let data = frame.iter().flat_map(|s| s.to_le_bytes()).collect();
        if self.loopback && self.listener.is_some_and(|s| s.sound) {
            let _ = self.output.try_send(audio::Command::Voice(
                i32::MIN,
                Vec::from(frame as Box<[i16]>),
                None,
                1.0,
            ));
        }
        Some(data)
    }
}

fn worker(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = thread::Builder::new().name(name.into()).spawn(f) {
        eprintln!("Cannot start {name}: {e}");
    }
}

fn local(path: &Path, max: usize) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    let info = file.metadata().ok()?;
    if !info.is_file() || info.len() > max as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(info.len() as usize);
    file.take(max as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= max).then_some(bytes)
}

fn cache(path: &Path, data: &[u8]) {
    use std::io::Write;
    let Some(dir) = path.parent() else { return };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let Ok(mut file) = fs::File::create_new(&tmp) else {
        return;
    };
    let written = file.write_all(data);
    drop(file);
    if written.is_err() || fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(tmp);
    }
}

use indev::session::https;
