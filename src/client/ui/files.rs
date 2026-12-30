use std::{fmt::Write, fs, path::Path};

use super::{widgets::Field, *};

const BOOKMARKS: &str = "indev_servers.dat";
const ROWS: usize = 5;

#[derive(Default)]
struct Server {
    name: String,
    address: String,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Mode {
    #[default]
    Join,
    Edit,
    Delete,
}

#[derive(Default)]
pub(super) struct Servers {
    entries: [Server; ROWS],
    mode: Mode,
    current: Server,
    player: String,
    password: String,
}

impl Servers {
    pub fn load(last_server: &str) -> Self {
        let mut servers = Self::default();
        servers.current.address = last_server.to_owned();
        if let Ok(source) = fs::read_to_string(BOOKMARKS) {
            servers.parse(&source);
        }
        servers
    }

    fn parse(&mut self, source: &str) {
        for line in source.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let Some((index, field)) = key.strip_prefix("server").and_then(|s| s.split_once('.'))
            else {
                continue;
            };
            let Some(entry) = index
                .parse::<usize>()
                .ok()
                .and_then(|i| self.entries.get_mut(i))
            else {
                continue;
            };
            match field {
                "name" if value != "-" => entry.name = value.to_owned(),
                "ip" => entry.address = value.replace('_', ":"),
                _ => (),
            }
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let mut source = String::new();
        for (i, s) in self.entries.iter().enumerate() {
            let name = if s.name.is_empty() { "-" } else { &s.name };
            writeln!(
                source,
                "server{i}.name:{name}\nserver{i}.ip:{}",
                s.address.replace(':', "_")
            )
            .unwrap();
        }
        fs::write(BOOKMARKS, source)
    }

    pub fn clear_password(&mut self) {
        self.password.clear();
    }
}

impl State {
    pub(super) fn server_list(&mut self) -> Option<Cmd> {
        self.servers.mode = Mode::Join;
        self.servers.clear_password();
        self.goto(Screen::Servers)
    }

    fn update_bookmark(&mut self, index: usize, server: Server) -> Option<Cmd> {
        let old = std::mem::replace(&mut self.servers.entries[index], server);
        if let Err(e) = self.servers.save() {
            self.servers.entries[index] = old;
            self.status = format!("Failed to save server list: {e}");
            return self.goto(Screen::Error);
        }
        self.server_list()
    }

    pub(super) fn multiplayer(
        &mut self,
        f: &Frame,
        username: &mut String,
        options: &mut Options,
    ) -> Option<Cmd> {
        let x = f.cx - 100;
        let y = f.h / 6;
        let s = &mut self.servers;
        if self.screen == Screen::Servers {
            f.heading("Join server", 20);
            let mut selected = None;
            for (i, slot) in s.entries.iter().enumerate() {
                let empty = slot.name.is_empty() || slot.address.is_empty();
                if f.button(
                    x,
                    y + i as i32 * 24,
                    200,
                    if empty { "-" } else { &slot.name },
                    s.mode == Mode::Edit || !empty,
                ) {
                    selected = Some(i);
                }
            }
            let edit = f.button(
                x,
                y + 132,
                100,
                if s.mode == Mode::Edit {
                    "Cancel"
                } else {
                    "Add/Edit..."
                },
                s.mode != Mode::Delete,
            );
            let delete = f.button(
                f.cx,
                y + 132,
                100,
                if s.mode == Mode::Delete {
                    "Cancel"
                } else {
                    "Delete..."
                },
                s.mode != Mode::Edit,
            );
            let direct = f.button(x, y + 168, 100, "Direct connect", s.mode == Mode::Join);
            let cancel = f.button(f.cx, y + 168, 100, "Cancel", true);

            if let Some(i) = selected {
                if s.mode == Mode::Delete {
                    return self.update_bookmark(i, Server::default());
                }
                let slot = &s.entries[i];
                s.current.name.clone_from(&slot.name);
                s.current.address.clone_from(&slot.address);
                s.player.clone_from(username);
                return self.goto(Screen::Server(Some(i)));
            }
            if edit || delete {
                s.mode = if s.mode != Mode::Join {
                    Mode::Join
                } else if edit {
                    Mode::Edit
                } else {
                    Mode::Delete
                };
                return None;
            }
            if direct {
                s.current.address.clone_from(&options.last_server);
                s.player.clone_from(username);
                return self.goto(Screen::Server(None));
            }
            if cancel || escape() {
                return self.goto(Screen::Title);
            }
            return None;
        }
        let Screen::Server(slot) = self.screen else {
            unreachable!()
        };
        let edit = s.mode == Mode::Edit;
        let enabled = if edit {
            f.heading("Enter server info:", 40);
            self.editor.tab(2);
            for (i, (name, text, max)) in [
                ("Name", &mut s.current.name, 32),
                ("Address", &mut s.current.address, 255),
            ]
            .into_iter()
            .enumerate()
            {
                let line = f.h / 3 + i as i32 * 44;
                f.text(name, x, line, 0xe0e0e0);
                self.editor
                    .field(f, i, x, line + 12, 200, text, max, Field::Text);
            }
            s.current.name.trim().len() > 1 && !s.current.address.trim().is_empty()
        } else {
            f.heading("Minecraft Indev Multiplayer", 20);
            self.editor.tab(3);
            for (i, (name, text, max, kind)) in [
                ("Address", &mut s.current.address, 255, Field::Text),
                ("Username", &mut s.player, 16, Field::Username),
                ("Password", &mut s.password, 64, Field::Password),
            ]
            .into_iter()
            .enumerate()
            {
                let line = y + i as i32 * 40;
                f.text(name, x, line, 0xe0e0e0);
                self.editor.field(f, i, x, line + 12, 200, text, max, kind);
            }
            !s.current.address.trim().is_empty() && !s.player.trim().is_empty()
        };
        let top = if edit { f.h / 4 + 120 } else { y + 132 };
        let submit = f.button(x, top, 200, if edit { "Save" } else { "Connect" }, enabled);
        let cancel = f.row(top + 24, "Cancel");
        if submit || (enabled && enter()) {
            let address = s.current.address.trim().to_owned();
            if edit {
                let name = s.current.name.trim().to_owned();
                return self.update_bookmark(slot.unwrap(), Server { name, address });
            }
            username.clone_from(&s.player);
            options.remember_username(username);
            options.last_server.clone_from(&address);
            options.save();
            return Some(Cmd::Connect(address, std::mem::take(&mut s.password)));
        }
        if cancel || escape() {
            return self.server_list();
        }
        None
    }
}

#[derive(Default)]
pub(super) struct Files {
    directory: PathBuf,
    entries: Vec<(PathBuf, bool)>,
    start: usize,
    name: String,
    error: String,
}

fn level_path(input: &str) -> PathBuf {
    let mut path = PathBuf::from(input.trim());
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("mclevel"))
    {
        path.as_mut_os_string().push(".mclevel");
    }
    path
}

impl Files {
    fn open_dir(&mut self, dir: PathBuf) {
        self.entries.clear();
        self.start = 0;
        self.error.clear();
        self.directory = dir;
        let listing = match fs::read_dir(&self.directory) {
            Ok(listing) => listing,
            Err(e) => {
                self.error = e.to_string();
                return;
            }
        };
        for entry in listing.flatten() {
            let path = entry.path();
            let folder = path.is_dir();
            if folder && entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if folder
                || path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("mclevel"))
            {
                self.entries.push((path, folder));
            }
        }
        self.entries
            .sort_unstable_by(|(a, ad), (b, bd)| ad.cmp(bd).then_with(|| a.cmp(b)));
    }
}

impl State {
    pub(super) fn list_files(&mut self, save: bool) -> Option<Cmd> {
        self.parent = self.screen;
        let dir = if self.files.directory.as_os_str().is_empty() {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        } else {
            self.files.directory.clone()
        };
        self.files.open_dir(dir);
        self.goto(Screen::Levels(save))
    }

    fn choose_path(&mut self, path: PathBuf, save: bool) -> Option<Cmd> {
        if path.is_dir() {
            self.files.open_dir(path);
            return self.goto(Screen::Levels(save));
        }
        if save && path.exists() {
            self.files.name = path.to_string_lossy().into_owned();
            return self.goto(Screen::Overwrite);
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            self.files.directory = parent.to_owned();
        }
        if save {
            Some(Cmd::Save(path))
        } else {
            Some(Cmd::Load(path))
        }
    }

    pub(super) fn level_files(&mut self, f: &Frame) -> Option<Cmd> {
        let x = f.cx - 100;
        let y = f.h / 6;
        let files = &mut self.files;
        match self.screen {
            Screen::Levels(save) => {
                f.heading(if save { "Save level" } else { "Load level" }, 12);
                let location = files.directory.to_string_lossy();
                let name = if f.font.width(&location) > f.w - 16 {
                    files
                        .directory
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                } else {
                    location
                };
                f.center(f.font.fit(&name, f.w - 16), f.cx, 25, 0xaaaaaa);
                let max = files.entries.len().saturating_sub(ROWS);
                let wheel = mouse_wheel().1;
                let mut start = files.start;
                if f.button(x - 24, y + 24, 20, "^", start > 0)
                    || wheel > 0.
                    || is_key_pressed(KeyCode::Up)
                {
                    start = start.saturating_sub(1);
                }
                if f.button(x - 24, y + 96, 20, "v", start < max)
                    || wheel < 0.
                    || is_key_pressed(KeyCode::Down)
                {
                    start = (start + 1).min(max);
                }
                let parent = f.button(x - 24, y, 20, "..", files.directory.parent().is_some());
                let mut selected = None;
                for i in 0..ROWS {
                    let line = y + i as i32 * 24;
                    let clicked = if let Some((path, folder)) = files.entries.get(start + i) {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        if *folder {
                            f.row(line, &format!("[{name}]"))
                        } else {
                            f.row(line, &name)
                        }
                    } else {
                        f.button(x, line, 200, "-", save)
                    };
                    if clicked {
                        selected = Some(start + i);
                    }
                }
                let browse = f.row(y + 132, if save { "Save file..." } else { "Load file..." });
                if !files.error.is_empty() {
                    f.center(f.font.fit(&files.error, f.w - 8), f.cx, y + 155, 0xff8888);
                }
                let cancel = f.row(y + 168, "Cancel");

                files.start = start;
                if parent {
                    files.open_dir(files.directory.parent().unwrap().to_owned());
                    return None;
                }
                if let Some(i) = selected {
                    if let Some((path, _)) = files.entries.get(i) {
                        let path = path.clone();
                        return self.choose_path(path, save);
                    }
                    files.name = files.directory.join("").to_string_lossy().into_owned();
                    return self.goto(Screen::File(true));
                }
                if browse {
                    files.name.clear();
                    return self.goto(Screen::File(save));
                }
                if cancel || escape() {
                    return self.goto(self.parent);
                }
            }
            Screen::File(save) => {
                f.heading(
                    if save {
                        "Enter level name:"
                    } else {
                        "Load level:"
                    },
                    40,
                );
                f.text("File path (.mclevel)", x, f.cy - 22, 0xe0e0e0);
                self.editor
                    .field(f, 0, x, f.cy - 10, 200, &mut files.name, 4096, Field::Text);
                let enabled = !files.name.trim().is_empty();
                let top = f.h / 4 + 120;
                let submit = f.button(x, top, 200, if save { "Save" } else { "Load" }, enabled);
                let cancel = f.row(top + 24, "Cancel");
                if submit || (enabled && enter()) {
                    let input = Path::new(files.name.trim());
                    let path = files.directory.join(input);
                    let path = if path.is_dir() {
                        path
                    } else {
                        files.directory.join(level_path(&files.name))
                    };
                    return self.choose_path(path, save);
                }
                if cancel || escape() {
                    return self.goto(Screen::Levels(save));
                }
            }
            Screen::Overwrite => {
                f.heading("Overwrite this level?", 40);
                f.heading(f.font.fit(&files.name, f.w - 24), f.cy - 20);
                let overwrite = f.row(f.cy + 12, "Overwrite");
                let cancel = f.row(f.cy + 36, "Cancel");
                if overwrite {
                    return Some(Cmd::Save(PathBuf::from(&files.name)));
                }
                if cancel || escape() {
                    return self.goto(Screen::Levels(true));
                }
            }
            _ => unreachable!(),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_legacy_bookmarks_and_ipv6_endpoints() {
        let mut servers = Servers::default();
        servers.parse("server1.name:friends\nserver1.ip:example.org_25599\nserver2.name:Local\nserver2.ip:[::1]:22222\nserver9.ip:discard\n");
        assert_eq!(servers.entries[1].address, "example.org:25599");
        assert_eq!(servers.entries[2].address, "[::1]:22222");
    }

    #[test]
    fn appends_level_extension_without_replacing_dotted_names() {
        assert_eq!(level_path("maps/a.b"), Path::new("maps/a.b.mclevel"));
        assert_eq!(level_path("world.MCLEVEL"), Path::new("world.MCLEVEL"));
    }
}
