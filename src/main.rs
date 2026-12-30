#![cfg_attr(windows, windows_subsystem = "windows")]

use indev::{
    generation,
    network::{Client, Poll},
    save, Action, Event, GenOptions, Player, Stack, World,
};
use macroquad::prelude::*;
use std::{
    env, io,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

macro_rules! asset {
    ($path:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/originals-src/in-20100223MP v0.1.7/",
            $path
        ))
    };
}
#[path = "client/media.rs"]
mod media;
#[path = "client/render.rs"]
mod render;
#[path = "client/screenshot.rs"]
mod screenshot;
#[path = "client/ui.rs"]
mod ui;
#[path = "client/window.rs"]
mod window;
use media::Media;
use render::Renderer;
use ui::{Cmd, Ui};

const HELP: &str = "Minecraft Indev MP (protocol 8)
Usage: indev [--name PLAYER] [--fullscreen] [--load FILE | --connect HOST[:PORT] | --new]
  --creative                Start a new creative level
  --seed NUMBER             Generate a reproducible level
  --size small|normal|huge  Default: normal
  --type inland|island|floating|flat
  --shape square|long|deep
  --theme normal|hell|paradise|woods

WASD move, Space jump/swim, mouse look, left mine/attack, right use/place,
middle pick, wheel/1-9 select, I inventory, B creative build, Q drop,
T multiplayer chat, F fog, F5 third person, F7 isometric PNG, F11 fullscreen,
Enter/R set/return to creative spawn, Esc menu (save before leaving).

For online-mode servers set INDEV_PROFILE_ID and INDEV_ACCESS_TOKEN to a
Minecraft profile UUID and session token (not a password).
INDEV_PASSWORD provides the server password. INDEV_OFFLINE disables skin
requests. Local music overrides: resources/music/*.ogg or *.wav; local skins:
legacyfix/skin/NAME.png. Names and passwords are not encrypted on protocol 8.";

struct Launch {
    name: Option<String>,
    command: Option<Cmd>,
    fullscreen: bool,
}
impl Launch {
    fn parse() -> Result<Option<Self>, String> {
        let mut args = env::args().skip(1);
        let mut launch = Self {
            name: None,
            command: None,
            fullscreen: false,
        };
        let mut opts = GenOptions::default();
        let mut new = false;
        while let Some(flag) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| format!("Missing value for {flag}"))
            };
            let mut choice = |choices: &[&str]| -> Result<u8, String> {
                let v = value()?;
                choices
                    .iter()
                    .position(|&s| s.eq_ignore_ascii_case(&v))
                    .map(|i| i as u8)
                    .ok_or_else(|| format!("{flag}: expected {}", choices.join("|")))
            };
            match flag.as_str() {
                "-h" | "--help" => return Ok(None),
                "--name" => launch.name = Some(value()?),
                "--fullscreen" => launch.fullscreen = true,
                "--connect" if launch.command.is_none() => {
                    launch.command = Some(Cmd::Connect(
                        value()?,
                        env::var("INDEV_PASSWORD").unwrap_or_else(|_| "-".into()),
                    ))
                }
                "--load" if launch.command.is_none() => {
                    launch.command = Some(Cmd::Load(value()?.into()))
                }
                "--new" => new = true,
                "--creative" => {
                    opts.survival = false;
                    new = true;
                }
                "--seed" => {
                    opts.seed = value()?
                        .parse()
                        .map_err(|_| "Expected unsigned integer seed")?;
                    new = true;
                }
                "--size" => {
                    opts.size = choice(&["small", "normal", "huge"])?;
                    new = true;
                }
                "--shape" => {
                    opts.shape = choice(&["square", "long", "deep"])?;
                    new = true;
                }
                "--theme" => {
                    opts.theme = choice(&["normal", "hell", "paradise", "woods"])?;
                    new = true;
                }
                "--type" => {
                    opts.kind = choice(&["inland", "island", "floating", "flat"])?;
                    new = true;
                }
                _ => return Err(format!("Unexpected option: {flag}")),
            }
        }
        if new {
            if launch.command.is_some() {
                return Err(
                    "Generation options cannot be combined with --load or --connect".into(),
                );
            }
            launch.command = Some(Cmd::Generate(opts));
        }
        Ok(Some(launch))
    }
}

fn main() {
    let launch = match Launch::parse() {
        Ok(Some(v)) => v,
        Ok(None) => {
            println!("{HELP}");
            return;
        }
        Err(msg) => {
            eprintln!("{msg}\n{HELP}");
            std::process::exit(2);
        }
    };
    macroquad::Window::from_config(
        macroquad::conf::Conf {
            miniquad_conf: Conf {
                window_title: "Minecraft Indev MP".into(),
                window_width: 960,
                window_height: 600,
                fullscreen: launch.fullscreen,
                window_resizable: true,
                high_dpi: cfg!(windows),
                // Leave pacing to the runtime Limit framerate switch. The
                // default swap interval waits for a refresh even when off.
                platform: macroquad::miniquad::conf::Platform {
                    swap_interval: Some(0),
                    ..Default::default()
                },
                ..Default::default()
            },
            default_filter_mode: FilterMode::Nearest,
            draw_call_vertex_capacity: 16384,
            draw_call_index_capacity: 24576,
            ..Default::default()
        },
        run(launch),
    );
}

struct Session {
    world: World,
    player: Player,
    network: Option<Client>,
    renderer: Renderer,
    digging: Option<(IVec3, u8)>,
    mining_held: bool,
    using_held: bool,
    left_delay: u8,
    right_delay: u8,
    dead: bool,
    time: f32,
}

impl Session {
    fn new((world, player, network): Loaded) -> Self {
        Self {
            renderer: Renderer::new(&player),
            world,
            player,
            network,
            digging: None,
            mining_held: false,
            using_held: false,
            left_delay: 0,
            right_delay: 0,
            dead: false,
            time: 0.0,
        }
    }
    fn action(&mut self, action: Action) {
        if let Some(client) = &mut self.network {
            client.action(&mut self.world, &mut self.player, action);
        } else {
            self.world.act(&mut self.player, action);
        }
    }
    fn resume(&self, ui: &mut Ui) {
        if self.dead {
            ui.death(self.network.is_some());
        } else {
            ui.playing_now();
        }
    }
    fn cancel_dig(&mut self) {
        if let Some((pos, face)) = self.digging.take() {
            self.action(Action::Dig(pos, face, 2));
        }
    }
    fn buttons(&mut self, primary: bool, secondary: bool) {
        if !primary {
            self.cancel_dig();
        }
        if !primary && !secondary {
            return;
        }
        let (block, mob) = self.world.target(&self.player);
        if primary && self.left_delay == 0 {
            if self.player.swing == 0.0 || self.player.swing >= 0.5 {
                self.action(Action::Swing);
            }
            if let Some(hit) = block {
                let hold = self.digging.is_some_and(|(p, _)| p == hit.pos);
                if !hold {
                    self.cancel_dig();
                    self.digging = Some((hit.pos, hit.face));
                }
                self.action(Action::Dig(hit.pos, hit.face, u8::from(hold)));
                if !self.player.survival || self.world.get(hit.pos) == 0 {
                    self.left_delay = if self.player.survival { 5 } else { 4 };
                    self.digging = None;
                }
            } else {
                self.cancel_dig();
                if let Some(id) = mob {
                    self.action(Action::Attack(id));
                    self.left_delay = 5;
                } else if self.player.survival {
                    self.left_delay = 10;
                }
            }
        }
        if secondary && self.right_delay == 0 {
            let (q, f) = block.map_or((IVec3::splat(-1), 255), |h| (h.pos, h.face));
            self.action(Action::Use(q, f));
            self.right_delay = 4;
        }
    }
    fn input(&mut self, ui: &mut Ui) {
        let keys = ui.options.keys;
        if is_key_pressed(KeyCode::Escape) {
            ui.pause();
            return;
        }
        if is_key_pressed(keys[6]) {
            self.action(Action::Inventory);
            ui.inventory();
            return;
        }
        if is_key_pressed(keys[11]) && !self.player.survival {
            ui.build();
            return;
        }
        if self.network.is_some() && (is_key_pressed(keys[7]) || is_key_pressed(KeyCode::Slash)) {
            ui.chat(is_key_pressed(KeyCode::Slash));
            return;
        }
        if is_key_pressed(keys[5]) {
            self.action(Action::Drop);
        }
        if is_key_pressed(keys[8]) {
            let reverse = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
            ui.options.distance = (ui.options.distance + if reverse { 3 } else { 1 }) % 4;
            ui.options.save();
        }
        if is_key_pressed(KeyCode::F5) {
            ui.options.third_person = !ui.options.third_person;
        }
        if is_key_pressed(KeyCode::F7) {
            ui.message(match screenshot::isometric(&self.world) {
                Ok(name) => format!("Saved {name}"),
                Err(e) => format!("Screenshot failed: {e}"),
            });
        }
        if !self.player.survival && self.network.is_none() {
            if is_key_pressed(keys[9]) {
                self.world.spawn = self.player.pos.floor().as_ivec3();
                self.world.spawn_yaw = self.player.yaw;
            }
            if is_key_pressed(keys[9]) || is_key_pressed(keys[10]) {
                self.world.respawn(&mut self.player, true);
            }
        }
        use KeyCode::*;
        for (i, key) in [Key1, Key2, Key3, Key4, Key5, Key6, Key7, Key8, Key9]
            .into_iter()
            .enumerate()
        {
            if is_key_pressed(key) {
                self.action(Action::Select(i));
            }
        }
        let wheel = mouse_wheel().1;
        if wheel != 0.0 {
            self.action(Action::Select(
                (self.player.inv.selected + if wheel > 0.0 { 8 } else { 1 }) % 9,
            ));
        }
        if !self.player.survival && is_mouse_button_pressed(MouseButton::Middle) {
            if let (Some(hit), _) = self.world.target(&self.player) {
                let id = match self.world.get(hit.pos) {
                    2 => 3,
                    7 => 4,
                    id => id as u16,
                };
                if let Some(i) = self.player.inv.slots[..9].iter().position(|s| s.id == id) {
                    self.action(Action::Select(i));
                } else if indev::item::CREATIVE.contains(&id) {
                    self.action(Action::Creative(
                        self.player.inv.selected,
                        Stack::new(id, 1),
                    ));
                }
            }
        }
    }
    fn frame(
        &mut self,
        programs: &render::Programs,
        ui: &mut Ui,
        media: &mut Media,
        dt: f32,
        input: &window::WindowInput,
    ) -> io::Result<Poll> {
        let grabbed = input.grabbed;
        let online = self.network.is_some();
        if let Some(client) = &mut self.network {
            if let Poll::LevelInit = client.poll(&mut self.world, &mut self.player)? {
                return Ok(Poll::LevelInit);
            }
            for msg in client.messages.drain(..) {
                ui.message(msg);
            }
            for (id, data) in client.voices.drain(..) {
                if let Some(e) = self.world.entities.iter().find(|e| e.id == id) {
                    media.voice_from(id, &data, e.center(), 1.0);
                }
            }
        } else {
            self.world.difficulty = ui.options.difficulty;
        }
        let active =
            input.focused && ui.playing() && self.player.health > 0 && self.player.window.is_none();
        if grabbed && active {
            let delta = input.mouse_counts();
            let speed = window::degrees_per_count(ui.options.sensitivity);
            self.player.yaw = (self.player.yaw + delta.x * speed) % 360.;
            self.player.pitch = (self.player.pitch
                + delta.y * speed * if ui.options.invert { -1.0 } else { 1.0 })
            .clamp(-89.99, 89.99);
        }
        // A click belongs to the screen where it began. Loading a level or
        // resuming before mouse-up must not turn a menu click into mining.
        let l_press = grabbed && active && is_mouse_button_pressed(MouseButton::Left);
        let r_press = grabbed && active && is_mouse_button_pressed(MouseButton::Right);
        self.mining_held =
            active && (l_press || self.mining_held) && is_mouse_button_down(MouseButton::Left);
        self.using_held =
            active && (r_press || self.using_held) && is_mouse_button_down(MouseButton::Right);
        if l_press {
            self.left_delay = 0;
        }
        if r_press {
            self.right_delay = 0;
        }
        if !self.mining_held && !l_press {
            self.cancel_dig();
        }
        if online || (input.focused && !ui.pauses()) {
            self.time += dt.min(0.25) * 20.0;
            let keys = ui.options.keys;
            let held = |i: usize| i32::from(active && is_key_down(keys[i])) as f32;
            let mut first = true;
            while self.time >= 1.0 {
                self.time -= 1.0;
                self.world.move_player(
                    &mut self.player,
                    held(0) - held(2),
                    held(3) - held(1),
                    held(4) > 0.0,
                );
                self.left_delay = self.left_delay.saturating_sub(1);
                self.right_delay = self.right_delay.saturating_sub(1);
                if self.player.window.is_none() {
                    self.buttons(
                        self.mining_held || first && l_press,
                        self.using_held || first && r_press,
                    );
                }
                first = false;
                if let Some(client) = &mut self.network {
                    client.tick(&mut self.world, &mut self.player);
                } else {
                    self.world.tick(&mut [&mut self.player]);
                    self.world.changes.clear();
                }
                self.renderer.tick_motion(&self.world, &self.player);
            }
            if first && (l_press || r_press) {
                self.buttons(l_press, r_press);
            }
        }
        if self.dead != (self.player.health <= 0) {
            self.dead = self.player.health <= 0;
            self.resume(ui);
        }
        if let Some(w) = &self.player.window {
            if ui.playing() {
                ui.inventory();
            }
            if w.kind == 3 {
                ui.set_skin(media.skin(&self.player.name));
            }
        }
        for ev in self.world.events.drain(..) {
            if let Event::Sound(name, pos, gain, pitch) = ev {
                media.sound(name, Some(pos), gain, pitch);
            }
            self.renderer.event(&ev);
        }
        let hit = if active {
            self.world.target(&self.player).0
        } else {
            None
        };
        self.renderer.draw(
            programs,
            &mut self.world,
            &self.player,
            media,
            hit,
            &ui.options,
            self.time,
        );
        Ok(Poll::Playing)
    }
}

type Loaded = (World, Player, Option<Client>);

fn load_async(
    task: impl FnOnce() -> io::Result<Loaded> + Send + 'static,
) -> mpsc::Receiver<io::Result<Loaded>> {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = tx.send(task());
    });
    rx
}
fn load(cmd: Cmd, name: &str) -> io::Result<Loaded> {
    match cmd {
        Cmd::Connect(address, password) => {
            let (client, world, player) = Client::connect(&address, name, &password)?;
            Ok((world, player, Some(client)))
        }
        Cmd::Load(path) => {
            let (world, saved) = save::load(&path)?;
            let mut player = saved.unwrap_or_else(|| Player::new(name, &world));
            player.name = name.into();
            Ok((world, player, None))
        }
        Cmd::Generate(options) => {
            let world = generation::generate(options, name);
            let player = Player::new(name, &world);
            Ok((world, player, None))
        }
        _ => unreachable!(),
    }
}

async fn run(launch: Launch) {
    let mut ui = Ui::new(launch.name);
    let mut media = Media::new();
    let programs = render::Programs::new();
    let mut microphones = 0;
    let mut fullscreen = launch.fullscreen;
    let mut initial = launch.command;
    let mut session: Option<Session> = None;
    let mut job: Option<mpsc::Receiver<io::Result<Loaded>>> = None;
    let mut input = window::WindowInput::new();
    prevent_quit();
    let mut present = Instant::now();
    loop {
        if is_quit_requested() {
            break;
        }
        let pause = input.begin_frame();
        if is_key_pressed(KeyCode::F11) {
            fullscreen = !fullscreen;
            set_fullscreen(fullscreen);
        }
        if let Some(rx) = &job {
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err(io::Error::other("Level worker stopped")))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                job = None;
                match result {
                    Ok(loaded) => {
                        println!(
                            "Playing {} ({} x {} x {})",
                            loaded.0.name, loaded.0.width, loaded.0.height, loaded.0.depth
                        );
                        session = Some(Session::new(loaded));
                        ui.playing_now();
                    }
                    Err(e) => {
                        if let Some(s) = &session {
                            s.resume(&mut ui);
                            ui.message(format!("Load failed: {e}"));
                        } else {
                            ui.error(e.to_string());
                        }
                    }
                }
            } else if is_key_pressed(KeyCode::Escape) {
                job = None;
                if let Some(s) = &session {
                    s.resume(&mut ui);
                } else {
                    ui.title();
                }
            }
        }
        if pause && ui.playing() {
            ui.pause();
        }
        if microphones != media.microphones().len() {
            ui.set_microphones(media.microphones());
            microphones = media.microphones().len();
        }
        let (eye, look) = session
            .as_ref()
            .map_or((Vec3::ZERO, Vec3::Z), |s| (s.player.eye(), s.player.look()));
        media.update(eye, look, ui.options.sound, ui.options.music);
        media.configure_mic(
            ui.options.microphone,
            ui.options.volume,
            ui.options.loopback,
        );
        let client = session.as_mut().and_then(|s| s.network.as_mut());
        if let Some(data) = media.capture(client.is_some() && ui.options.voice) {
            if let Some(client) = client {
                client.voice(data);
            }
        }
        clear_background(BLACK);
        if let Some(s) = session.as_mut().filter(|_| job.is_none()) {
            match s.frame(&programs, &mut ui, &mut media, get_frame_time(), &input) {
                Ok(Poll::Playing) => {}
                Ok(Poll::LevelInit) => {
                    // Drop the old world and its GPU resources on the render thread.
                    // Only the live connection and local player cross dimensions.
                    let client = s.network.take().unwrap();
                    let player = session.take().unwrap().player;
                    ui.loading("Changing level\nEsc to cancel");
                    job = Some(load_async(move || {
                        let (client, world, player) = client.change_level(player)?;
                        Ok((world, player, Some(client)))
                    }));
                }
                Err(e) => {
                    session = None;
                    ui.error(format!("Connection lost\n{e}"));
                }
            }
        }
        let playing = ui.playing();
        let online = session.as_ref().is_some_and(|s| s.network.is_some());
        let command = initial
            .take()
            .or_else(|| ui.draw(session.as_ref().map(|s| (&s.world, &s.player)), online));
        if playing && ui.playing() {
            if let Some(s) = &mut session {
                s.input(&mut ui);
            }
        }
        if ui.take_click() {
            media.sound("random.click", None, 1., 1.);
        }
        if let Some(cmd) = command {
            match cmd {
                Cmd::Quit => break,
                Cmd::Title => {
                    ui.title();
                    session = None;
                }
                Cmd::Chat(msg) => {
                    if let Some(c) = session.as_mut().and_then(|s| s.network.as_mut()) {
                        c.chat(&msg);
                    }
                }
                Cmd::Act(a) => {
                    if let Some(s) = &mut session {
                        s.action(a);
                    }
                }
                Cmd::Save(path) => {
                    if let Some(s) = &mut session {
                        ui.loading("Saving level\nWriting..");
                        ui.draw(None, false);
                        next_frame().await;
                        let result = save::save(&path, &s.world, Some(&s.player));
                        ui.playing_now();
                        ui.message(match result {
                            Ok(()) => format!("Saved {}", path.display()),
                            Err(e) => format!("Save failed: {e}"),
                        });
                    }
                }
                task => {
                    // A failed or cancelled load must not discard an unsaved level.
                    let user = ui.username.clone();
                    ui.loading(match &task {
                        Cmd::Generate(_) => "Generating level\nBuilding terrain..",
                        Cmd::Load(_) => "Loading level\nReading..",
                        _ => "Connecting to the server\nEsc to cancel",
                    });
                    job = Some(load_async(move || load(task, &user)));
                }
            }
        }
        input.capture(ui.playing());
        // Pace presentations, including time spent swapping the previous frame.
        // Keep the deadline across short sleep overruns, never catch up a stall.
        if ui.options.limit {
            present += Duration::from_secs_f64(1. / 60.);
            let now = Instant::now();
            if present > now {
                thread::sleep(present - now);
            } else {
                present = now;
            }
        } else {
            present = Instant::now();
        }
        next_frame().await;
    }
    media.capture(false);
    input.capture(false);
}
