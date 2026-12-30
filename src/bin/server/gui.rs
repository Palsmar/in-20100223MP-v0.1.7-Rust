use crate::{Config, Server};
use macroquad::prelude::*;
use std::{
    collections::VecDeque,
    io,
    sync::{
        mpsc::{self, Receiver, SyncSender},
        OnceLock,
    },
    thread,
    time::Duration,
};

static UPDATES: OnceLock<SyncSender<Update>> = OnceLock::new();
enum Update {
    Message(String),
    Players(Vec<String>, usize),
}

pub(super) fn message(text: &str) {
    if let Some(tx) = UPDATES.get() {
        let _ = tx.try_send(Update::Message(text.into()));
    }
}

pub(super) fn sample(server: &Server) {
    if let Some(tx) = UPDATES.get() {
        let names = server
            .clients
            .iter()
            .map(|c| c.player.name.clone())
            .collect();
        let _ = tx.try_send(Update::Players(names, server.world.entities.len()));
    }
}

pub(super) fn launch(
    config: Config,
    commands: SyncSender<String>,
    input: Receiver<String>,
) -> io::Result<()> {
    let (tx, rx) = mpsc::sync_channel(256);
    UPDATES.set(tx).ok().expect("one server per process");
    let handle = thread::Builder::new()
        .name("indev-server".into())
        .spawn(move || crate::serve(config, input))?;
    macroquad::Window::from_config(
        Conf {
            window_title: "Minecraft server".into(),
            window_width: 854,
            window_height: 480,
            ..Default::default()
        },
        async move {
            prevent_quit();
            let mut view = View::default();
            let mut closing = false;
            while !handle.is_finished() {
                for update in rx.try_iter().take(256) {
                    view.update(update);
                }
                if is_quit_requested() && !closing {
                    closing = commands.send("stop".into()).is_ok();
                }
                if !closing {
                    view.input(&commands);
                }
                view.draw();
                thread::sleep(Duration::from_millis(32));
                next_frame().await;
            }
            if let Err(e) = handle.join().expect("server thread stopped") {
                eprintln!("Server error: {e}");
                std::process::exit(1);
            }
        },
    );
    Ok(())
}

const ROW: f32 = 18.;
const LEFT: f32 = 250.;
const INK: Color = Color::new(0.1, 0.12, 0.15, 1.);
const PANEL: Color = Color::new(0.9, 0.91, 0.92, 1.);
const EDGE: Color = Color::new(0.56, 0.59, 0.63, 1.);

#[derive(Default)]
struct View {
    lines: VecDeque<String>,
    scroll: usize,
    users: Vec<String>,
    first_user: usize,
    stats: String,
    history: VecDeque<u64>,
    memory: String,
    cmd: String,
    last: String,
}
fn label(s: &str, x: f32, y: f32) {
    draw_text(s, x, y, 17., INK);
}
fn panel(title: &str, x: f32, y: f32, w: f32, h: f32) {
    draw_rectangle_lines(x, y, w, h, 2., EDGE);
    draw_rectangle(
        x + 6.,
        y - 7.,
        measure_text(title, None, 17, 1.).width + 10.,
        16.,
        PANEL,
    );
    label(title, x + 11., y + 5.);
    draw_rectangle(x + 6., y + 14., w - 12., h - 20., WHITE);
}
fn rows(height: f32) -> usize {
    (height / ROW).floor().max(1.) as usize
}

impl View {
    fn update(&mut self, update: Update) {
        match update {
            Update::Message(line) => {
                let mut part = String::new();
                let mut width = 0.;
                let max_width = (screen_width() - LEFT - 36.).max(60.);
                for c in line.chars() {
                    let mut buf = [0; 4];
                    let advance = measure_text(c.encode_utf8(&mut buf), None, 17, 1.).width;
                    if width + advance > max_width || c == '\n' {
                        self.push(std::mem::take(&mut part));
                        width = 0.;
                    }
                    if !c.is_control() {
                        part.push(c);
                        width += advance;
                    }
                }
                self.push(part);
            }
            Update::Players(users, entities) => {
                self.stats = format!("Entities: {entities}   Players: {}", users.len());
                self.users = users;
                if let Some(kb) = std::fs::read_to_string("/proc/self/status")
                    .ok()
                    .and_then(|s| {
                        s.lines().find_map(|l| {
                            l.strip_prefix("VmRSS:")?
                                .split_whitespace()
                                .next()?
                                .parse::<u64>()
                                .ok()
                        })
                    })
                {
                    self.memory = format!("Memory use: {} MB", kb / 1024);
                    if self.history.len() == 218 {
                        self.history.pop_front();
                    }
                    self.history.push_back(kb);
                }
            }
        }
    }
    fn push(&mut self, line: String) {
        if self.lines.len() == 1000 {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        if self.scroll > 0 {
            self.scroll += 1;
        }
    }
    fn input(&mut self, tx: &SyncSender<String>) {
        while let Some(c) = get_char_pressed() {
            if !c.is_control() && self.cmd.len() < 1024 {
                self.cmd.push(c);
            }
        }
        if is_key_pressed(KeyCode::Up) {
            self.cmd.clone_from(&self.last);
        }
        if is_key_pressed(KeyCode::Down) || is_key_pressed(KeyCode::Escape) {
            self.cmd.clear();
        }
        if is_key_pressed(KeyCode::Backspace) {
            self.cmd.pop();
        }
        if (is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter))
            && !self.cmd.trim().is_empty()
        {
            if tx.try_send(self.cmd.clone()).is_ok() {
                self.scroll = 0;
                self.push(format!("> {}", self.cmd));
                self.last = std::mem::take(&mut self.cmd);
            } else {
                self.push("Command queue full".into());
            }
        }
        let wheel = mouse_wheel().1.signum() as isize;
        if mouse_wheel().1 != 0.0 {
            if mouse_position().0 < LEFT {
                self.first_user = self.first_user.saturating_add_signed(-wheel * 3);
            } else {
                self.scroll = self.scroll.saturating_add_signed(wheel * 3);
            }
        }
    }
    fn draw(&mut self) {
        let w = screen_width();
        let h = screen_height();
        clear_background(PANEL);
        panel("Stats", 6., 12., LEFT - 12., 180.);
        panel("Players", 6., 207., LEFT - 12., h - 213.);
        panel("Log and chat", LEFT + 2., 12., w - LEFT - 8., h - 18.);
        let high = self
            .history
            .iter()
            .max()
            .copied()
            .unwrap_or(1)
            .max(64 * 1024) as f32;
        for (i, &kb) in self.history.iter().rev().enumerate() {
            let y = kb as f32 / high * 90.;
            draw_rectangle(232. - i as f32, 126. - y, 1., y, MAROON);
        }
        label(&self.memory, 20., 146.);
        label(&self.stats, 20., 166.);
        let count = rows(h - 237.);
        self.first_user = self.first_user.min(self.users.len().saturating_sub(count));
        for (i, name) in self
            .users
            .iter()
            .skip(self.first_user)
            .take(count)
            .enumerate()
        {
            label(name, 18., 237. + i as f32 * ROW);
        }
        let count = rows(h - 73.);
        self.scroll = self.scroll.min(self.lines.len().saturating_sub(count));
        let first = self.lines.len().saturating_sub(count + self.scroll);
        for (i, line) in self.lines.iter().skip(first).take(count).enumerate() {
            label(line, LEFT + 14., 42. + i as f32 * ROW);
        }
        draw_rectangle_lines(LEFT + 8., h - 42., w - LEFT - 20., 30., 2., EDGE);
        let mut text = self.cmd.as_str();
        while !text.is_empty() && measure_text(text, None, 17, 1.).width > w - LEFT - 55. {
            text = &text[text.chars().next().unwrap().len_utf8()..];
        }
        label(">", LEFT + 14., h - 22.);
        label(text, LEFT + 28., h - 22.);
        if get_time().fract() < 0.55 {
            draw_rectangle(
                LEFT + 29. + measure_text(text, None, 17, 1.).width,
                h - 36.,
                1.,
                18.,
                INK,
            );
        }
    }
}
