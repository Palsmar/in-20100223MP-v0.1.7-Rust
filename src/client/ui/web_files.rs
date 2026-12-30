use super::{widgets::Field, *};
use crate::storage::Browse;

const ROWS: usize = 5;

#[derive(Default)]
pub(super) struct Files {
    pending: Option<Browse>,
    entries: Vec<PathBuf>,
    start: usize,
    name: String,
    error: String,
}

impl Files {
    fn poll(&mut self) -> Option<Cmd> {
        let result = self.pending.as_ref()?.poll()?;
        let request = self.pending.take()?;
        match result {
            Ok(mut names) => match request {
                Browse::List => self.entries = names,
                // Cancelling the browser's file picker yields an empty selection.
                Browse::Import => return names.pop().map(Cmd::Load),
            },
            Err(e) => self.error = e.to_string(),
        }
        None
    }

    fn path(&self) -> PathBuf {
        let mut path = PathBuf::from(self.name.trim());
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mclevel"))
        {
            path.as_mut_os_string().push(".mclevel");
        }
        path
    }
}

impl State {
    pub(super) fn list_files(&mut self, save: bool) -> Option<Cmd> {
        self.parent = self.screen;
        self.files = Files {
            pending: Some(Browse::List.start()),
            ..Files::default()
        };
        self.goto(Screen::Levels(save))
    }

    pub(super) fn level_files(&mut self, f: &Frame) -> Option<Cmd> {
        let x = f.cx - 100;
        let files = &mut self.files;
        match self.screen {
            Screen::Levels(save) => {
                if let Some(cmd) = files.poll() {
                    return Some(cmd);
                }
                f.heading(if save { "Save level" } else { "Load level" }, 12);
                let status = match files.pending {
                    Some(Browse::List) => "Reading worlds...",
                    Some(Browse::Import) => "Choose a .mclevel file...",
                    None if save && !files.error.is_empty() => "Browser storage unavailable",
                    None if files.entries.is_empty() && files.error.is_empty() => {
                        "No levels saved in this browser"
                    }
                    None => "Saved in this browser",
                };
                f.center(status, f.cx, 25, 0xaaaaaa);
                let y = f.h / 6;
                let ready = files.pending.is_none();
                let max = files.entries.len().saturating_sub(ROWS);
                let wheel = mouse_wheel().1;
                if f.button(x - 24, y, 20, "^", files.start > 0)
                    || wheel > 0.
                    || is_key_pressed(KeyCode::Up)
                {
                    files.start = files.start.saturating_sub(1);
                }
                if f.button(x - 24, y + 96, 20, "v", files.start < max)
                    || wheel < 0.
                    || is_key_pressed(KeyCode::Down)
                {
                    files.start = (files.start + 1).min(max);
                }
                for i in 0..ROWS {
                    let path = files.entries.get(files.start + i);
                    let label = path.and_then(|p| p.to_str()).unwrap_or("-");
                    let enabled = ready && (save || path.is_some());
                    if f.button(x, y + i as i32 * 24, 200, label, enabled) {
                        if let Some(path) = path {
                            if !save {
                                return Some(Cmd::Load(path.clone()));
                            }
                            files.name = label.to_owned();
                            return self.goto(Screen::Overwrite);
                        }
                        files.name.clear();
                        return self.goto(Screen::File(true));
                    }
                }
                let action = if save {
                    "Save as..."
                } else {
                    "Open .mclevel file..."
                };
                if f.button(x, y + 132, 200, action, ready) {
                    if save {
                        files.name.clear();
                        return self.goto(Screen::File(true));
                    }
                    files.error.clear();
                    files.pending = Some(Browse::Import.start());
                }
                if !files.error.is_empty() {
                    f.center(f.font.fit(&files.error, f.w - 8), f.cx, y + 155, 0xff8888);
                }
                if f.row(y + 168, "Cancel") || escape() {
                    return self.goto(self.parent);
                }
            }
            Screen::File(true) => {
                f.heading("Enter level name:", 40);
                let y = f.cy - 30;
                self.editor
                    .field(f, 0, x, y, 200, &mut files.name, 64, Field::Text);
                let has_slash = files.name.contains(['/', '\\']);
                if has_slash {
                    f.center("Use a name without slashes", f.cx, y + 22, 0xff8888);
                } else if !files.error.is_empty() {
                    f.center("Browser storage unavailable", f.cx, y + 22, 0xff8888);
                }
                let valid = !files.name.trim().is_empty() && !has_slash;
                let can_save = valid && files.error.is_empty();
                if f.button(x, y + 32, 200, "Save in browser", can_save) || (can_save && enter()) {
                    let path = files.path();
                    if files.entries.contains(&path) {
                        files.name = path.to_string_lossy().into_owned();
                        return self.goto(Screen::Overwrite);
                    }
                    return Some(Cmd::Save(path));
                }
                if f.button(x, y + 56, 200, "Download .mclevel", valid) {
                    return Some(Cmd::Save(PathBuf::from("/").join(files.path())));
                }
                if f.row(y + 80, "Cancel") || escape() {
                    return self.goto(Screen::Levels(true));
                }
            }
            Screen::Overwrite => {
                f.heading("Overwrite this level?", 40);
                f.heading(f.font.fit(&files.name, f.w - 24), f.cy - 20);
                if f.row(f.cy + 12, "Overwrite") {
                    return Some(Cmd::Save(PathBuf::from(&files.name)));
                }
                if f.row(f.cy + 36, "Cancel") || escape() {
                    return self.goto(Screen::Levels(true));
                }
            }
            _ => unreachable!(),
        }
        None
    }
}
