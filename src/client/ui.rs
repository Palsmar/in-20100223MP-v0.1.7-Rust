use std::cell::Cell;
use std::path::PathBuf;

use indev::{item, Action, GenOptions, Player, Stack, World};
use macroquad::prelude::*;

#[path = "ui/art.rs"]
mod art;
#[cfg_attr(not(target_arch = "wasm32"), path = "ui/files.rs")]
#[cfg_attr(target_arch = "wasm32", path = "ui/web_files.rs")]
mod files;
#[path = "ui/hud.rs"]
mod hud;
#[path = "ui/inventory.rs"]
mod inventory;
#[path = "ui/menus.rs"]
mod menus;
#[path = "ui/options.rs"]
mod options;
#[path = "ui/servers.rs"]
mod servers;
#[path = "ui/widgets.rs"]
mod widgets;

pub(crate) use art::{glyphs, PixelFont};
use art::{Art, Frame};
use files::Files;
use hud::Hud;
use inventory::Build;
pub use options::Options;
use servers::Servers;
use widgets::Editor;

pub enum Cmd {
    Generate(GenOptions),
    Load(PathBuf),
    Save(PathBuf),
    Connect(String, String),
    Title,
    #[cfg(not(target_arch = "wasm32"))]
    Quit,
    Chat(String),
    Act(Action),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Title,
    Generate,
    Levels(bool),
    File(bool),
    Overwrite,
    Servers,
    Server(Option<usize>),
    Options,
    Controls,
    Voice,
    Credits,
    Loading,
    Error,
    Play,
    Pause,
    Chat,
    Death(bool),
    Inventory,
    Build,
}

pub struct Ui {
    pub username: String,
    pub options: Options,
    art: Art,
    state: State,
    clicked: Cell<bool>,
}

struct State {
    screen: Screen,
    // Levels and generation can be reached from the title, death or pause screen.
    parent: Screen,
    splash: &'static str,
    status: String,
    generator: GenOptions,
    files: Files,
    servers: Servers,
    editor: Editor,
    binding: Option<usize>,
    dragging: bool,
    microphones: Vec<String>,
    selected_input: usize,
    build: Build,
    hud: Hud,
}

impl Ui {
    pub fn new(name: Option<String>) -> Self {
        let options = Options::load();
        let username = name.unwrap_or_else(|| options.username.clone());
        let state = State {
            screen: Screen::Title,
            parent: Screen::Title,
            splash: menus::splash(),
            status: String::new(),
            generator: GenOptions::default(),
            files: Files::default(),
            servers: Servers::load(&options.last_server),
            editor: Editor::default(),
            binding: None,
            dragging: false,
            microphones: vec!["System default".into()],
            selected_input: 0,
            build: Build::default(),
            hud: Hud::default(),
        };
        Self {
            username,
            options,
            art: Art::new(),
            state,
            clicked: Cell::new(false),
        }
    }

    pub fn font(&self) -> &PixelFont {
        &self.art.font
    }

    pub fn set_skin(&mut self, skin: Option<Texture2D>) {
        self.art.skin = skin;
    }

    #[cfg(target_arch = "wasm32")]
    pub fn microphone_error(&mut self, message: String) {
        if self.state.screen == Screen::Voice {
            self.options.mic_status = message;
        } else {
            self.options.mic_status.clear();
            self.message(message);
        }
    }

    pub fn set_microphones(&mut self, devices: impl IntoIterator<Item = String>) {
        self.state.microphones.truncate(1);
        self.state.microphones.extend(devices);
        if self.options.microphone >= self.state.microphones.len() {
            self.options.microphone = 0;
        }
        self.state.selected_input = self.options.microphone;
    }

    pub fn playing(&self) -> bool {
        self.state.screen == Screen::Play
    }

    pub fn pauses(&self) -> bool {
        !matches!(
            self.state.screen,
            Screen::Play | Screen::Death(_) | Screen::Inventory | Screen::Build
        )
    }

    pub fn playing_now(&mut self) {
        if matches!(self.state.screen, Screen::Loading | Screen::Title) {
            self.state.hud.reset_world();
        }
        self.state.screen = Screen::Play;
    }

    pub fn inventory(&mut self) {
        self.state.screen = Screen::Inventory;
    }

    pub fn build(&mut self) {
        self.state.build = Build::default();
        self.state.screen = Screen::Build;
    }

    pub fn pause(&mut self) {
        self.state.screen = Screen::Pause;
    }

    pub fn chat(&mut self, slash: bool) {
        self.state.screen = Screen::Chat;
        self.state.hud.start_chat(slash);
        self.state.editor.focus(0);
        while get_char_pressed().is_some() {}
    }

    pub fn message(&mut self, msg: String) {
        self.state.hud.message(&self.art.font, msg);
    }

    pub fn title(&mut self) {
        self.state.screen = Screen::Title;
        self.state.splash = menus::splash();
        self.state.hud.reset_world();
        self.state.servers.clear_password();
        self.art.skin = None;
    }

    pub fn loading(&mut self, msg: &str) {
        self.state.screen = Screen::Loading;
        self.state.status.clear();
        self.state.status.push_str(msg);
    }

    pub fn error(&mut self, msg: String) {
        self.state.screen = Screen::Error;
        self.state.status = msg;
    }

    pub fn death(&mut self, online: bool) {
        self.state.screen = Screen::Death(online);
    }

    pub fn take_click(&mut self) -> bool {
        self.clicked.take()
    }

    pub fn draw(&mut self, game: Option<(&World, &Player)>, online: bool) -> Option<Cmd> {
        let f = Frame::begin(&self.art, &self.clicked);
        let result = self
            .state
            .draw(&f, game, online, &mut self.username, &mut self.options);
        while get_char_pressed().is_some() {}
        gl_use_default_material();
        set_default_camera();
        result
    }
}

impl State {
    fn goto(&mut self, next: Screen) -> Option<Cmd> {
        self.screen = next;
        self.dragging = false;
        self.binding = None;
        self.editor.focus(0);
        None
    }

    fn draw(
        &mut self,
        f: &Frame,
        game: Option<(&World, &Player)>,
        online: bool,
        username: &mut String,
        options: &mut Options,
    ) -> Option<Cmd> {
        use Screen::*;
        let show_world = game.is_some() && !matches!(self.screen, Title | Loading | Error);
        if let Some((world, player)) = game.filter(|_| show_world) {
            self.hud.draw(
                f,
                world,
                player,
                online,
                options.fps,
                self.screen,
                &mut self.editor,
            );
            #[cfg(target_arch = "wasm32")]
            if online && options.voice && options.mic_status.is_empty() {
                f.right("Mic ON", if options.fps { 14 } else { 2 }, 0x80ff80);
            }
        }
        match self.screen {
            Play | Chat | Death(_) | Error => (),
            _ if show_world => f.gradient(0, 0, f.w, f.h, 0x60050500, 0xa0303060),
            _ => f.background(),
        }
        match self.screen {
            Play => None,
            Chat => self.chat_input(f),
            Build | Inventory => {
                let Some((_, player)) = game else {
                    return self.goto(Title);
                };
                self.container(f, player, options)
            }
            Options | Controls | Voice => self.settings(f, options, online, game.is_some()),
            Servers | Server(_) => self.multiplayer(f, username, options),
            Levels(_) | File(_) | Overwrite => self.level_files(f),
            _ => self.menus(f, online, game.map(|(_, p)| p)),
        }
    }
}

fn escape() -> bool {
    is_key_pressed(KeyCode::Escape)
}
fn enter() -> bool {
    is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter)
}
fn shift() -> bool {
    is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift)
}
fn now_seed() -> u64 {
    indev::unix_time().as_nanos() as u64
}
