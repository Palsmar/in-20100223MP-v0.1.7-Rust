use std::fmt::Write;
#[cfg(not(target_arch = "wasm32"))]
use std::fs;

use super::{widgets::Field, *};

#[cfg(not(target_arch = "wasm32"))]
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
        #[cfg(not(target_arch = "wasm32"))]
        let source = fs::read_to_string(BOOKMARKS).ok();
        #[cfg(target_arch = "wasm32")]
        let source = crate::web::Settings::Servers.read();
        if let Some(source) = source {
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
                "url" => value.clone_into(&mut entry.address),
                "ip" => entry.address = value.replace('_', ":"),
                _ => (),
            }
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let mut source = String::new();
        for (i, s) in self.entries.iter().enumerate() {
            let name = if s.name.is_empty() { "-" } else { &s.name };
            writeln!(source, "server{i}.name:{name}").unwrap();
            if cfg!(target_arch = "wasm32") {
                writeln!(source, "server{i}.url:{}", s.address).unwrap();
            } else {
                writeln!(source, "server{i}.ip:{}", s.address.replace(':', "_")).unwrap();
            }
        }
        #[cfg(target_arch = "wasm32")]
        return crate::web::Settings::Servers.write(&source);
        #[cfg(not(target_arch = "wasm32"))]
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
                (
                    if cfg!(target_arch = "wasm32") {
                        "Address (host:port or ws/wss URL)"
                    } else {
                        "Address"
                    },
                    &mut s.current.address,
                    255,
                    Field::Text,
                ),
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
            s.clear_password();
            return self.server_list();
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
}
