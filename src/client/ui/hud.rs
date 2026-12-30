use std::collections::VecDeque;

use super::{art::PixelFont, widgets::Field, *};

#[derive(Default)]
pub(super) struct Hud {
    messages: VecDeque<(String, f64)>,
    input: String,
    history: VecDeque<String>,
    history_index: usize,
    draft: String,
    scroll: usize,
    health: i16,
    old_health: i16,
    hurt_at: f64,
    hotbar: [Stack; 9],
    collected: [f64; 9],
    memory_lines: [String; 2],
    memory_refresh: f64,
    stats: [String; 4],
    stats_start: f64,
    frames: u32,
}

impl Hud {
    pub fn reset_world(&mut self) {
        self.messages.clear();
        self.health = 20;
        self.old_health = 20;
        self.hurt_at = -1.;
        self.hotbar.fill(Stack::default());
        self.collected.fill(-1.);
        self.scroll = 0;
        self.frames = 0;
    }

    pub fn start_chat(&mut self, slash: bool) {
        self.input.clear();
        if slash {
            self.input.push('/');
        }
        self.draft.clear();
        self.history_index = 0;
        self.scroll = 0;
    }

    pub fn message(&mut self, font: &PixelFont, mut message: String) {
        let now = get_time();
        loop {
            let end = font.fit(&message, 320).len();
            if end == message.len() {
                self.messages.push_front((message, now));
                break;
            }
            let rest = message.split_off(end);
            self.messages.push_front((message, now));
            message = rest;
        }
        self.messages.truncate(50);
    }

    pub fn memory(&mut self, f: &Frame, color: u32) {
        if f.time >= self.memory_refresh {
            self.memory_refresh = f.time + 1.;
            #[cfg(target_arch = "wasm32")]
            {
                let pages = std::arch::wasm32::memory_size(0);
                self.memory_lines[0] = format!("WASM memory: {}MB", pages / 16);
            }
            #[cfg(target_os = "linux")]
            let value = |source: &str, key: &str| {
                source
                    .lines()
                    .find_map(|s| s.strip_prefix(key))
                    .and_then(|s| s.split_ascii_whitespace().next())
                    .and_then(|s| s.parse::<u64>().ok())
            };
            #[cfg(target_os = "linux")]
            if let (Ok(sys), Ok(process)) = (
                std::fs::read_to_string("/proc/meminfo"),
                std::fs::read_to_string("/proc/self/status"),
            ) {
                if let (Some(total), Some(free), Some(used)) = (
                    value(&sys, "MemTotal:"),
                    value(&sys, "MemAvailable:"),
                    value(&process, "VmRSS:"),
                ) {
                    self.memory_lines = [
                        format!("Free memory: {}% of {}MB", free * 100 / total, total / 1024),
                        format!(
                            "Allocated memory: {}% ({}MB)",
                            used * 100 / total,
                            used / 1024
                        ),
                    ];
                }
            }
        }
        for (i, s) in self.memory_lines.iter().enumerate() {
            f.right(s, 2 + i as i32 * 10, color);
        }
    }

    fn debug(&mut self, f: &Frame, w: &World, p: &Player) {
        let elapsed = f.time - self.stats_start;
        if self.frames == 0 || elapsed >= 0.5 {
            let fps = if self.frames == 0 {
                get_fps()
            } else {
                (self.frames as f64 / elapsed).round() as i32
            };
            self.stats_start = f.time;
            self.frames = 0;
            self.stats = [
                format!("Minecraft Indev ({fps} fps)"),
                format!(
                    "C: {} dirty. W: {}x{}x{}",
                    w.dirty.len(),
                    w.width,
                    w.height,
                    w.depth
                ),
                format!("E: {}. T: {}", w.entities.len(), w.time),
                format!("x: {:.1} y: {:.1} z: {:.1}", p.pos.x, p.pos.y, p.pos.z),
            ];
        }
        self.frames += 1;
        for (i, s) in self.stats.iter().enumerate() {
            f.text(s, 2, 2 + i as i32 * 10, 0xffffff);
        }
        self.memory(f, 0xe0e0e0);
    }

    fn survival(&mut self, f: &Frame, w: &World, p: &Player) {
        if self.health != p.health {
            if self.health > p.health {
                self.old_health = self.health;
                self.hurt_at = f.time;
            }
            self.health = p.health;
        }
        let elapsed = ((f.time - self.hurt_at) * 20.) as i32;
        let blink = elapsed < 10 && (20 - elapsed) / 3 % 2 == 1;
        let mut seed = (w.ticks.wrapping_mul(312871) ^ 0x5deece66d) & 0xffffffffffff;
        let armor = p.armor();
        let icons = &f.icons;
        for i in 0..10 {
            let x = f.cx - 91 + i * 8;
            let mut y = f.h - 32;
            if armor > 0 {
                let fill = (armor - i * 2).clamp(0, 2);
                f.blit(icons, f.cx + 82 - i * 8, y, 16 + fill * 9, 9, 9, 9);
            }
            if self.health <= 4 {
                seed = seed.wrapping_mul(0x5deece66d).wrapping_add(11) & 0xffffffffffff;
                y += (seed >> 47) as i32;
            }
            f.blit(icons, x, y, if blink { 25 } else { 16 }, 0, 9, 9);
            let draw_heart = |health: i16, u| {
                let fill = health as i32 - i * 2;
                if fill > 0 {
                    f.blit(icons, x, y, if fill == 1 { u + 9 } else { u }, 0, 9, 9);
                }
            };
            if blink {
                draw_heart(self.old_health, 70);
            }
            draw_heart(self.health, 52);
        }
        if matches!(w.get(p.eye().floor().as_ivec3()), 8 | 9) {
            let air = p.air.clamp(0, 300);
            for i in 0..(air + 29) / 30 {
                let u = if i < (air + 27) / 30 { 16 } else { 25 };
                f.blit(icons, f.cx - 91 + i * 8, f.h - 41, u, 18, 9, 9);
            }
        }
    }

    pub fn draw(
        &mut self,
        f: &Frame,
        w: &World,
        p: &Player,
        online: bool,
        fps: bool,
        screen: Screen,
        editor: &mut Editor,
    ) {
        f.blit(&f.gui, f.cx - 91, f.h - 22, 0, 0, 182, 22);
        f.blit(
            &f.gui,
            f.cx - 92 + p.inv.selected as i32 * 20,
            f.h - 23,
            0,
            22,
            24,
            22,
        );
        f.crosshair();
        if p.survival {
            self.survival(f, w, p);
        }
        for i in 0..9 {
            let stack = p.inv.slots[i];
            let prev = self.hotbar[i];
            if stack.id != prev.id || stack.count > prev.count {
                self.collected[i] = f.time;
            }
            self.hotbar[i] = stack;
            let pop = (1. - (f.time - self.collected[i]) * 4.).clamp(0., 1.) as f32;
            f.stack(stack, f.cx - 88 + i as i32 * 20, f.h - 19, pop);
        }
        if fps {
            self.debug(f, w, p);
        } else {
            self.frames = 0;
            f.text("Minecraft Indev", 2, 2, 0xffffff);
        }
        let chat = screen == Screen::Chat;
        let count = if chat { 20 } else { 10 };
        if chat {
            let wheel = mouse_wheel().1;
            let delta = if is_key_pressed(KeyCode::PageUp) {
                20
            } else if is_key_pressed(KeyCode::PageDown) {
                -20
            } else if wheel > 0. {
                3
            } else if wheel < 0. {
                -3
            } else {
                0
            };
            self.scroll = (self.scroll as i32 + delta)
                .clamp(0, self.messages.len().saturating_sub(count) as i32)
                as usize;
        }
        // Leave the selected-slot outline, hearts and air bubbles visible on
        // narrow windows and when displaying long messages or file paths.
        let baseline = if !p.survival {
            f.h - 33
        } else if matches!(w.get(p.eye().floor().as_ivec3()), 8 | 9) {
            f.h - 51
        } else {
            f.h - 42
        };
        for (i, (line, time)) in self
            .messages
            .iter()
            .skip(if chat { self.scroll } else { 0 })
            .take(count)
            .enumerate()
        {
            if chat || f.time - *time < 10. {
                f.text(line, 2, baseline - i as i32 * 9, 0xffffff);
            }
        }
        if online && is_key_down(KeyCode::Tab) {
            f.gradient(f.cx - 128, f.cy - 80, 256, 148, 0xcc000000, 0xdd444444);
            f.heading("Connected players:", f.cy - 76);
            let names = std::iter::once(p.name.as_str()).chain(
                w.entities
                    .iter()
                    .filter(|e| e.kind == 0 && e.name != p.name)
                    .map(|e| e.name.as_str()),
            );
            for (i, name) in names.take(32).enumerate() {
                let x = f.cx - 120 + (i as i32 % 2) * 120;
                let y = f.cy - 64 + (i as i32 / 2) * 8;
                let hover = chat && f.over(x, y, 120, 8);
                f.label(
                    name,
                    x + if hover { 2 } else { 0 },
                    y,
                    if hover { 0xffffff } else { 0xeeeeee },
                );
                if hover && f.left {
                    if !self.input.is_empty()
                        && !self.input.ends_with(' ')
                        && self.input.len() < 100
                    {
                        self.input.push(' ');
                    }
                    self.input.extend(
                        name.chars()
                            .filter(char::is_ascii)
                            .take(100usize.saturating_sub(self.input.len())),
                    );
                    editor.focus(0);
                }
            }
            f.heading(&w.name, f.cy - 104);
            f.heading(&format!("Map by {}", w.author), f.cy - 96);
        }
    }
}

impl State {
    pub(super) fn chat_input(&mut self, f: &Frame) -> Option<Cmd> {
        let h = &mut self.hud;
        let up = is_key_pressed(KeyCode::Up);
        let down = is_key_pressed(KeyCode::Down);
        if (up && h.history_index < h.history.len()) || (down && h.history_index > 0) {
            if h.history_index == 0 {
                h.draft.clone_from(&h.input);
            }
            if up {
                h.history_index += 1;
            } else {
                h.history_index -= 1;
            }
            h.input.clone_from(if h.history_index == 0 {
                &h.draft
            } else {
                &h.history[h.history_index - 1]
            });
            self.editor.focus(0);
        }
        self.editor
            .field(f, 0, 2, f.h - 14, f.w - 4, &mut h.input, 100, Field::Chat);
        if escape() || enter() {
            self.screen = Screen::Play;
            if !escape() && !h.input.trim().is_empty() {
                let msg = h.input.trim().to_owned();
                if h.history.front() != Some(&msg) {
                    h.history.push_front(msg.clone());
                    h.history.truncate(50);
                }
                return Some(Cmd::Chat(msg));
            }
        }
        None
    }
}
