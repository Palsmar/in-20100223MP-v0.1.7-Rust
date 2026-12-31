#[path = "media/skin.rs"]
mod skin;

use crate::ui::Ui;
use glam::Vec3;
use indev::{network::Client, Packet};

include!(concat!(env!("OUT_DIR"), "/sounds.rs"));

#[link(wasm_import_module = "env")]
extern "C" {
    fn indev_voice_play(
        id: i32,
        data: *const u8,
        x: f32,
        y: f32,
        z: f32,
        volume: f32,
        frame_time: f32,
    );
    fn indev_voice_clear();
    fn indev_mic_start(socket: u32, device: usize, packet: *const u8, len: usize);
    fn indev_mic_stop();
    fn indev_mic_update(gain: f32, loopback: bool, error: *mut u8, capacity: usize) -> i32;
    fn indev_mic_devices() -> i32;
    fn indev_mic_label(index: i32, text: *mut u8, capacity: usize) -> usize;
    fn indev_audio_register(name: *const u8, len: usize, data: *const u8, size: usize);
    fn indev_audio_listener(
        x: f32,
        y: f32,
        z: f32,
        fx: f32,
        fy: f32,
        fz: f32,
        ux: f32,
        uy: f32,
        uz: f32,
        sound: bool,
        music: bool,
    ) -> bool;
    fn indev_audio_play(
        name: *const u8,
        len: usize,
        positional: bool,
        x: f32,
        y: f32,
        z: f32,
        volume: f32,
        pitch: f32,
    );
}

pub struct Media {
    skins: skin::Skins,
    listener: Option<(Vec3, Vec3, bool, bool)>,
    microphone: Option<(u32, usize)>,
    online: bool,
}

impl Media {
    pub fn new() -> Self {
        // Only the static sample offsets are retained by JS. A nameless entry is music.
        unsafe {
            for &(name, data) in EFFECTS {
                indev_audio_register(name.as_ptr(), name.len(), data.as_ptr(), data.len());
            }
            for data in MUSIC {
                indev_audio_register(std::ptr::null(), 0, data.as_ptr(), data.len());
            }
        }
        Self {
            skins: skin::Skins::new(),
            listener: None,
            microphone: None,
            online: false,
        }
    }

    pub fn voice_from(&mut self, id: i32, data: &[u8], pos: Vec3, volume: f32) {
        if data.len() == 1024 {
            let frame_time = macroquad::time::get_frame_time();
            unsafe { indev_voice_play(id, data.as_ptr(), pos.x, pos.y, pos.z, volume, frame_time) };
        }
    }

    pub fn update_voice(&mut self, client: Option<&Client>, ui: &mut Ui) {
        let opts = &mut ui.options;
        if client.is_none() {
            if !self.online {
                return;
            }
            unsafe { indev_voice_clear() };
            opts.voice = false;
            opts.loopback = false;
            opts.mic_status.clear();
        }
        self.online = client.is_some();
        let target = client
            .filter(|_| opts.voice)
            .map(|c| (c.websocket_id(), opts.microphone));
        if target != self.microphone {
            if self.microphone.is_some() {
                unsafe { indev_mic_stop() };
            }
            self.microphone = target;
            opts.mic_status.clear();
            if let Some((socket, device)) = target {
                // Capture runs between render ticks. Give JS a reusable frame from
                // the normal protocol codec; only the 1024 PCM bytes change.
                let mut packet = [0; 1029];
                Packet::Microphone(-1, Vec::new())
                    .write(&mut &mut packet[..])
                    .unwrap();
                unsafe { indev_mic_start(socket, device, packet.as_ptr(), packet.len()) };
                opts.mic_status.push_str("Waiting for microphone access...");
            }
        }
        if target.is_some() {
            let mut error = [0; 128];
            let state = unsafe {
                indev_mic_update(
                    opts.volume * 10.0,
                    opts.loopback,
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            // Pending, live, or a terminal error. Never automatically retry a refusal.
            match state {
                -1 => (),
                0 => opts.mic_status.clear(),
                n => {
                    self.microphone = None;
                    opts.voice = false;
                    ui.microphone_error(String::from_utf8_lossy(&error[..n as usize]).into_owned());
                }
            }
        }

        // Process a lost input before updating indices so an unplug cannot
        // silently start a different microphone.
        let count = unsafe { indev_mic_devices() };
        if count >= 0 {
            ui.set_microphones((0..count).map(|i| {
                let mut name = [0; 256];
                let len = unsafe { indev_mic_label(i, name.as_mut_ptr(), name.len()) };
                String::from_utf8_lossy(&name[..len]).into_owned()
            }));
        }
    }

    pub fn skin(&mut self, name: &str) -> Option<macroquad::texture::Texture2D> {
        self.skins.get(name)
    }

    pub fn update(&mut self, eye: Vec3, look: Vec3, sound: bool, music: bool) {
        self.skins.update();
        let state = (eye, look, sound, music);
        if self.listener == Some(state) {
            return;
        }
        let forward = look.try_normalize().unwrap_or(Vec3::Z);
        let right = forward.cross(Vec3::Y).try_normalize().unwrap_or(-Vec3::X);
        let up = right.cross(forward);
        // Keep sending the initial orientation until a gesture creates the audio context.
        if unsafe {
            indev_audio_listener(
                eye.x, eye.y, eye.z, forward.x, forward.y, forward.z, up.x, up.y, up.z, sound,
                music,
            )
        } {
            self.listener = Some(state);
        }
    }

    pub fn sound(&mut self, name: &str, pos: Option<Vec3>, volume: f32, pitch: f32) {
        if volume <= 0.0 || name.len() > 128 {
            return;
        }
        let p = pos.unwrap_or(Vec3::ZERO);
        // JS reads the borrowed name synchronously, before starting any decode.
        unsafe {
            indev_audio_play(
                name.as_ptr(),
                name.len(),
                pos.is_some(),
                p.x,
                p.y,
                p.z,
                volume,
                pitch,
            );
        }
    }
}
