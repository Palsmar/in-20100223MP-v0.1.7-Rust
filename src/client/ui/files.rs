use std::{fs, path::Path};

use super::{widgets::Field, *};

const ROWS: usize = 5;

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
    fn appends_level_extension_without_replacing_dotted_names() {
        assert_eq!(level_path("maps/a.b"), Path::new("maps/a.b.mclevel"));
        assert_eq!(level_path("world.MCLEVEL"), Path::new("world.MCLEVEL"));
    }
}
