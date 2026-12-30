use std::fmt::Write;
#[cfg(not(target_arch = "wasm32"))]
use std::fs;

use super::*;

const BINDINGS: [&str; 12] = [
    "Forward",
    "Left",
    "Back",
    "Right",
    "Jump",
    "Drop",
    "Inventory",
    "Chat",
    "Toggle fog",
    "Save location",
    "Load location",
    "Build",
];
const DISTANCES: [&str; 4] = ["FAR", "NORMAL", "SHORT", "TINY"];
const DIFFICULTIES: [&str; 4] = ["Peaceful", "Easy", "Normal", "Hard"];

// Keep options.txt interoperable with legacy LWJGL key codes.
const KEYS: &[(u16, KeyCode)] = {
    use KeyCode::*;
    &[
        (1, Escape),
        (2, Key1),
        (3, Key2),
        (4, Key3),
        (5, Key4),
        (6, Key5),
        (7, Key6),
        (8, Key7),
        (9, Key8),
        (10, Key9),
        (11, Key0),
        (12, Minus),
        (13, Equal),
        (14, Backspace),
        (15, Tab),
        (16, Q),
        (17, W),
        (18, E),
        (19, R),
        (20, T),
        (21, Y),
        (22, U),
        (23, I),
        (24, O),
        (25, P),
        (26, LeftBracket),
        (27, RightBracket),
        (28, Enter),
        (29, LeftControl),
        (30, A),
        (31, S),
        (32, D),
        (33, F),
        (34, G),
        (35, H),
        (36, J),
        (37, K),
        (38, L),
        (39, Semicolon),
        (40, Apostrophe),
        (41, GraveAccent),
        (42, LeftShift),
        (43, Backslash),
        (44, Z),
        (45, X),
        (46, C),
        (47, V),
        (48, B),
        (49, N),
        (50, M),
        (51, Comma),
        (52, Period),
        (53, Slash),
        (54, RightShift),
        (55, KpMultiply),
        (56, LeftAlt),
        (57, Space),
        (58, CapsLock),
        (59, F1),
        (60, F2),
        (61, F3),
        (62, F4),
        (63, F5),
        (64, F6),
        (65, F7),
        (66, F8),
        (67, F9),
        (68, F10),
        (69, NumLock),
        (70, ScrollLock),
        (71, Kp7),
        (72, Kp8),
        (73, Kp9),
        (74, KpSubtract),
        (75, Kp4),
        (76, Kp5),
        (77, Kp6),
        (78, KpAdd),
        (79, Kp1),
        (80, Kp2),
        (81, Kp3),
        (82, Kp0),
        (83, KpDecimal),
        (87, F11),
        (88, F12),
        (100, F13),
        (101, F14),
        (102, F15),
        (103, F16),
        (104, F17),
        (105, F18),
        (113, F19),
        (141, KpEqual),
        (156, KpEnter),
        (157, RightControl),
        (181, KpDivide),
        (183, PrintScreen),
        (184, RightAlt),
        (197, Pause),
        (199, Home),
        (200, Up),
        (201, PageUp),
        (203, Left),
        (205, Right),
        (207, End),
        (208, Down),
        (209, PageDown),
        (210, Insert),
        (211, Delete),
        (219, LeftSuper),
        (220, RightSuper),
        (221, Menu),
        (256, F20),
        (257, F21),
        (258, F22),
        (259, F23),
        (260, F24),
        (261, F25),
        (262, World1),
        (263, World2),
        (264, Back),
    ]
};

pub struct Options {
    pub sound: bool,
    pub music: bool,
    pub invert: bool,
    pub fps: bool,
    pub bob_view: bool,
    pub anaglyph: bool,
    pub limit: bool,
    pub third_person: bool,
    pub voice: bool,
    #[cfg(target_arch = "wasm32")]
    pub mic_status: String,
    pub microphone: usize,
    pub loopback: bool,
    pub distance: u8,
    pub difficulty: u8,
    pub sensitivity: f32,
    pub volume: f32,
    pub keys: [KeyCode; 12],
    pub(super) last_server: String,
    pub(super) username: String,
}

impl Default for Options {
    fn default() -> Self {
        use KeyCode::*;
        Self {
            sound: true,
            music: true,
            invert: false,
            fps: false,
            bob_view: true,
            anaglyph: false,
            limit: false,
            third_person: false,
            voice: false,
            #[cfg(target_arch = "wasm32")]
            mic_status: String::new(),
            microphone: 0,
            loopback: false,
            distance: 0,
            difficulty: 2,
            sensitivity: 0.3,
            volume: 0.25,
            keys: [W, A, S, D, Space, Q, I, T, F, Enter, R, B],
            last_server: String::new(),
            username: "Player".into(),
        }
    }
}

impl Options {
    pub(super) fn load() -> Self {
        let mut opts = Self::default();
        #[cfg(not(target_arch = "wasm32"))]
        let source = fs::read_to_string("options.txt").ok();
        #[cfg(target_arch = "wasm32")]
        let source = crate::web::Settings::Options.read();
        if let Some(source) = source {
            opts.read(&source);
        }
        opts
    }

    pub(super) fn remember_username(&mut self, name: &str) {
        if (1..=16).contains(&name.len())
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            name.clone_into(&mut self.username);
        }
    }

    fn read(&mut self, source: &str) {
        for line in source.lines() {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let boolean = value == "true";
            let slider = || {
                value
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| v.clamp(0., 1.))
            };
            match name {
                "music" => self.music = boolean,
                "sound" => self.sound = boolean,
                "invertYMouse" => self.invert = boolean,
                "showFrameRate" => self.fps = boolean,
                "bobView" => self.bob_view = boolean,
                "anaglyph3d" => self.anaglyph = boolean,
                "limitFramerate" => self.limit = boolean,
                "viewDistance" => self.distance = value.parse().unwrap_or(self.distance).min(3),
                "difficulty" => self.difficulty = value.parse().unwrap_or(self.difficulty).min(3),
                "lastServer" if cfg!(target_arch = "wasm32") => {
                    value.clone_into(&mut self.last_server)
                }
                "lastServer" => self.last_server = value.replace('_', ":"),
                "username" => self.remember_username(value),
                // Browser device indices only identify inputs in the current permission session.
                #[cfg(not(target_arch = "wasm32"))]
                "microphone" => self.microphone = value.parse().unwrap_or(0),
                "slider_Mouse" => self.sensitivity = slider().unwrap_or(self.sensitivity),
                "slider_Voice" => self.volume = slider().unwrap_or(self.volume),
                _ => {
                    let Some(key) = name.strip_prefix("key_") else {
                        continue;
                    };
                    let Some(index) = BINDINGS.iter().position(|&s| s == key) else {
                        continue;
                    };
                    if let Ok(id) = value.parse::<u16>() {
                        if let Some((_, key)) = KEYS.iter().find(|(code, _)| *code == id) {
                            self.keys[index] = *key;
                        }
                    }
                }
            }
        }
    }

    // Voice transmission is always opt-in for this session, never loaded from disk.
    fn encode(&self) -> String {
        let mut text = format!(
            "music:{}\nsound:{}\ninvertYMouse:{}\nshowFrameRate:{}\nviewDistance:{}\n\
             bobView:{}\nanaglyph3d:{}\nlimitFramerate:{}\ndifficulty:{}\nlastServer:{}\n\
             username:{}\nmicrophone:{}\n",
            self.music,
            self.sound,
            self.invert,
            self.fps,
            self.distance,
            self.bob_view,
            self.anaglyph,
            self.limit,
            self.difficulty,
            if cfg!(target_arch = "wasm32") {
                std::borrow::Cow::Borrowed(self.last_server.as_str())
            } else {
                std::borrow::Cow::Owned(self.last_server.replace(':', "_"))
            },
            self.username,
            self.microphone
        );
        for (binding, key) in BINDINGS.iter().zip(self.keys) {
            if let Some((id, _)) = KEYS.iter().find(|(_, k)| *k == key) {
                writeln!(text, "key_{binding}:{id}").unwrap();
            }
        }
        writeln!(
            text,
            "slider_Mouse:{}\nslider_Voice:{}",
            self.sensitivity, self.volume
        )
        .unwrap();
        text
    }

    pub fn save(&self) {
        #[cfg(target_arch = "wasm32")]
        let result = crate::web::Settings::Options.write(&self.encode());
        #[cfg(not(target_arch = "wasm32"))]
        let result = fs::write("options.txt", self.encode());
        if let Err(e) = result {
            eprintln!("Failed to save options: {e}");
        }
    }
}

fn on(value: bool) -> &'static str {
    if value {
        "ON"
    } else {
        "OFF"
    }
}

fn key_name(key: KeyCode) -> String {
    use KeyCode::*;
    match key {
        Enter => "RETURN".into(),
        LeftShift => "LSHIFT".into(),
        RightShift => "RSHIFT".into(),
        LeftControl => "LCONTROL".into(),
        RightControl => "RCONTROL".into(),
        LeftAlt => "LMENU".into(),
        RightAlt => "RMENU".into(),
        _ => format!("{key:?}")
            .trim_start_matches("Key")
            .to_ascii_uppercase(),
    }
}

impl State {
    pub(super) fn settings(
        &mut self,
        f: &Frame,
        opts: &mut Options,
        online: bool,
        in_game: bool,
    ) -> Option<Cmd> {
        let y = f.h / 6;
        let x = f.cx - 100;
        let pair = |i: usize| (f.cx - 155 + (i as i32 % 2) * 160, y + 24 * (i as i32 / 2));
        let done = f.row(y + 168, "Done");
        match self.screen {
            Screen::Controls => {
                f.heading("Controls", 20);
                let mut selected = None;
                for (i, name) in BINDINGS.iter().enumerate() {
                    let (x, y) = pair(i);
                    let mut label = format!("{name}: {}", key_name(opts.keys[i]));
                    if self.binding == Some(i) {
                        label = format!("> {label} <");
                    }
                    if f.button(x, y, 150, &label, true) {
                        selected = Some(i);
                    }
                }
                if let Some(i) = self.binding {
                    if let Some(key) = get_last_key_pressed() {
                        if !matches!(key, KeyCode::Escape | KeyCode::Unknown | KeyCode::F11) {
                            opts.keys[i] = key;
                            opts.save();
                        }
                        self.binding = None;
                        return None;
                    }
                }
                if let Some(i) = selected {
                    self.binding = Some(i);
                    return None;
                }
            }
            Screen::Voice => {
                f.heading("Voice Chat", 20);
                let voice = f.button(
                    x,
                    y,
                    200,
                    &format!("Microphone: {}", on(opts.voice)),
                    online,
                );
                let input = &self.microphones[self.selected_input];
                let cycle = f.button(
                    x,
                    y + 44,
                    200,
                    &format!("Input: {input}"),
                    self.microphones.len() > 1,
                );
                let loopback = f.row(y + 84, &format!("Loopback Voice: {}", on(opts.loopback)));
                let apply = f.button(
                    x,
                    y + 144,
                    200,
                    "Apply",
                    opts.microphone != self.selected_input,
                );
                f.slider(x, y + 22, 200, &mut self.dragging, &mut opts.volume, true);
                #[cfg(target_arch = "wasm32")]
                if !opts.mic_status.is_empty() {
                    f.center(
                        &opts.mic_status,
                        f.cx,
                        y + 118,
                        if opts.voice { 0xffffa0 } else { 0xff9090 },
                    );
                }

                if voice {
                    opts.voice = !opts.voice;
                } else if cycle {
                    self.selected_input = (self.selected_input + 1) % self.microphones.len();
                } else if loopback {
                    opts.loopback = !opts.loopback;
                } else if apply {
                    opts.microphone = self.selected_input;
                    opts.save();
                }
            }
            _ => {
                f.heading("Options", 12);
                let rows = [
                    ("Music", on(opts.music)),
                    ("Sound", on(opts.sound)),
                    ("Invert mouse", on(opts.invert)),
                    ("Show FPS", on(opts.fps)),
                    ("Render distance", DISTANCES[opts.distance as usize]),
                    ("View bobbing", on(opts.bob_view)),
                    ("3d anaglyph", on(opts.anaglyph)),
                    ("Limit framerate", on(opts.limit)),
                    ("Difficulty", DIFFICULTIES[opts.difficulty as usize]),
                ];
                let mut selected = None;
                for (i, (name, value)) in rows.iter().enumerate() {
                    let (x, y) = pair(i);
                    let enabled = i != 7 || !cfg!(target_arch = "wasm32");
                    if f.button(x, y - 12, 150, &format!("{name}: {value}"), enabled) {
                        selected = Some(i);
                    }
                }
                let voice = f.button(x, y + 108, 200, "Voice chat...", online);
                let controls = f.row(y + 132, "Controls...");
                let (sx, sy) = pair(9);
                f.slider(
                    sx,
                    sy - 12,
                    150,
                    &mut self.dragging,
                    &mut opts.sensitivity,
                    false,
                );

                if let Some(i) = selected {
                    match i {
                        0 => opts.music = !opts.music,
                        1 => opts.sound = !opts.sound,
                        2 => opts.invert = !opts.invert,
                        3 => opts.fps = !opts.fps,
                        4 => opts.distance = (opts.distance + 1) % 4,
                        5 => opts.bob_view = !opts.bob_view,
                        6 => opts.anaglyph = !opts.anaglyph,
                        7 => opts.limit = !opts.limit,
                        _ => opts.difficulty = (opts.difficulty + 1) % 4,
                    }
                    opts.save();
                    return None;
                }
                if voice {
                    opts.save();
                    self.selected_input = opts.microphone;
                    return self.goto(Screen::Voice);
                }
                if controls {
                    opts.save();
                    return self.goto(Screen::Controls);
                }
            }
        }
        if done || escape() {
            opts.save();
            return self.goto(if self.screen != Screen::Options {
                Screen::Options
            } else if in_game {
                Screen::Pause
            } else {
                Screen::Title
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_name_survives_options_round_trip_without_credentials() {
        let mut opts = Options::default();
        opts.read("username:OldUser\npassword:do-not-store\n");
        opts.remember_username("New_User42");
        let text = opts.encode();
        assert!(!text.contains("do-not-store"));

        let mut restored = Options::default();
        restored.read(&text);
        assert_eq!(restored.username, "New_User42");
        restored.read("username:\nusername:bad name\nusername:longer_than_16_chars\n");
        assert_eq!(restored.username, "New_User42");
    }

    #[test]
    fn imported_options_keep_legacy_controls_and_reject_invalid_sliders() {
        let mut opts = Options::default();
        opts.read("key_Build:200\nkey_Inventory:18\nslider_Mouse:0.7\nslider_Mouse:NaN\nlastServer:example.org_1234\n");
        assert_eq!(opts.keys[11], KeyCode::Up);
        assert_eq!(opts.keys[6], KeyCode::E);
        assert_eq!(opts.sensitivity, 0.7);
        assert_eq!(opts.last_server, "example.org:1234");
    }
}
