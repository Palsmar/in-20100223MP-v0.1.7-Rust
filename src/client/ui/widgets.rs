use super::*;

impl Frame<'_> {
    fn press(&self, active: bool) -> bool {
        let pressed = active && self.left;
        if pressed {
            self.clicked.set(true);
        }
        pressed
    }

    pub fn button(&self, x: i32, y: i32, w: i32, s: &str, enabled: bool) -> bool {
        let hot = self.over(x, y, w, 20);
        let (v, color) = if !enabled {
            (46, 0xa0a0a0)
        } else if hot {
            (86, 0xffffa0)
        } else {
            (66, 0xe0e0e0)
        };
        let left = w / 2;
        self.blit(&self.gui, x, y, 0, v, left, 20);
        self.blit(&self.gui, x + left, y, 200 - (w - left), v, w - left, 20);
        self.center(self.font.fit(s, w - 6), x + w / 2, y + 6, color);
        self.press(enabled && hot)
    }

    pub fn row(&self, y: i32, s: &str) -> bool {
        self.button(self.cx - 100, y, 200, s, true)
    }

    pub fn slider(
        &self,
        x: i32,
        y: i32,
        w: i32,
        dragging: &mut bool,
        value: &mut f32,
        voice: bool,
    ) {
        let hot = self.over(x, y, w, 20);
        if self.press(hot) {
            *dragging = true;
        }
        if *dragging {
            *value = ((self.mx - x - 4) as f32 / (w - 8) as f32).clamp(0., 1.);
            if !is_mouse_button_down(MouseButton::Left) {
                *dragging = false;
            }
        }
        let name = if voice {
            format!("Mic. Amplifier: {}%", (*value * 1000.) as u32)
        } else {
            format!("Mouse Sensitivity: {}%", (*value * 200.) as u32)
        };
        let filled = 4 + (*value * (w - 8) as f32) as i32;
        self.blit(&self.gui, x, y, 0, 46, w / 2, 20);
        self.blit(&self.gui, x + w / 2, y, 200 - w / 2, 46, w / 2, 20);
        self.blit(&self.gui, x, y, 0, 66, filled, 20);
        self.blit(&self.gui, x + filled, y, 196, 66, 4, 20);
        self.center(
            &name,
            x + w / 2,
            y + 6,
            if hot { 0xffffa0 } else { 0xe0e0e0 },
        );
    }
}

#[derive(Default)]
pub(super) struct Editor {
    active: usize,
    cursor: usize,
    anchor: usize,
    repeat: Option<(KeyCode, f64)>,
    blink: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Text,
    Chat,
    Password,
    Username,
}

impl Editor {
    pub fn focus(&mut self, field: usize) {
        self.active = field;
        self.cursor = usize::MAX;
        self.anchor = usize::MAX;
        self.blink = get_time();
        self.repeat = None;
    }

    pub fn tab(&mut self, count: usize) {
        if is_key_pressed(KeyCode::Tab) {
            self.focus((self.active + if shift() { count - 1 } else { 1 }) % count);
        }
    }

    fn repeating(&mut self, key: KeyCode, now: f64) -> bool {
        if is_key_pressed(key) {
            self.repeat = Some((key, now + 0.4));
            return true;
        }
        if let Some((held, when)) = self.repeat {
            if held == key {
                if !is_key_down(key) {
                    self.repeat = None;
                } else if now >= when {
                    self.repeat = Some((key, now + 0.04));
                    return true;
                }
            }
        }
        false
    }

    fn selection(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn remove_selection(&mut self, text: &mut String) -> bool {
        let range = self.selection();
        if range.is_empty() {
            return false;
        }
        self.cursor = range.start;
        self.anchor = self.cursor;
        text.replace_range(range, "");
        true
    }

    fn insert(&mut self, text: &mut String, ch: char, max: usize, kind: Field) {
        if ch.is_control() {
            return;
        }
        if kind == Field::Username && !ch.is_ascii_alphanumeric() && ch != '_' {
            return;
        }
        if kind == Field::Chat
            && !(ch.is_ascii_alphanumeric() || " ,.:-_'*!\"#%/()=+?[]{}<>".contains(ch))
        {
            return;
        }
        self.remove_selection(text);
        if text.chars().count() < max {
            text.insert(self.cursor, ch);
            self.cursor += ch.len_utf8();
            self.anchor = self.cursor;
        }
    }

    fn input(&mut self, text: &mut String, max: usize, kind: Field, now: f64) {
        use KeyCode::*;
        // Desktops such as GNOME may consume Super's release when switching activities.
        let ctrl = is_key_down(LeftControl)
            || is_key_down(RightControl)
            || (cfg!(target_os = "macos") && (is_key_down(LeftSuper) || is_key_down(RightSuper)));
        let old = self.cursor;
        if ctrl && is_key_pressed(A) {
            self.anchor = 0;
            self.cursor = text.len();
        }
        if ctrl
            && (is_key_pressed(C) || is_key_pressed(X))
            && !self.selection().is_empty()
            && kind != Field::Password
        {
            macroquad::miniquad::window::clipboard_set(&text[self.selection()]);
            if is_key_pressed(X) {
                self.remove_selection(text);
            }
        }
        if ctrl && is_key_pressed(V) {
            if let Some(paste) = macroquad::miniquad::window::clipboard_get() {
                for ch in paste.chars().take(max) {
                    self.insert(text, ch, max, kind);
                }
            }
        }
        let before = text[..self.cursor]
            .chars()
            .next_back()
            .map_or(0, char::len_utf8);
        let after = text[self.cursor..].chars().next().map_or(0, char::len_utf8);
        let movement = if self.repeating(Left, now) {
            Some(self.cursor - before)
        } else if self.repeating(Right, now) {
            Some(self.cursor + after)
        } else if is_key_pressed(Home) {
            Some(0)
        } else if is_key_pressed(End) {
            Some(text.len())
        } else {
            None
        };
        if let Some(pos) = movement {
            self.cursor = pos;
            if !shift() {
                self.anchor = pos;
            }
        } else if self.repeating(Backspace, now) {
            if !self.remove_selection(text) && before != 0 {
                text.replace_range(self.cursor - before..self.cursor, "");
                self.cursor -= before;
                self.anchor = self.cursor;
            }
        } else if self.repeating(Delete, now) && !self.remove_selection(text) && after != 0 {
            text.remove(self.cursor);
        }
        if !ctrl {
            while let Some(ch) = get_char_pressed() {
                self.insert(text, ch, max, kind);
            }
        }
        if self.cursor != old {
            self.blink = now;
        }
    }

    pub fn field(
        &mut self,
        f: &Frame,
        field: usize,
        x: i32,
        y: i32,
        w: i32,
        text: &mut String,
        max: usize,
        kind: Field,
    ) {
        let chat = kind == Field::Chat;
        let h = if chat { 12 } else { 20 };
        let clicked = f.left && f.over(x, y, w, h);
        if clicked && self.active != field {
            self.focus(field);
        }
        let active = field == self.active;
        if chat {
            f.rect(x, y, w, h, 0x80000000);
            f.text("> ", x + 2, y + 2, 0xe0e0e0);
        } else {
            f.rect(x - 1, y - 1, w + 2, h + 2, 0xffa0a0a0);
            f.rect(x, y, w, h, 0xff000000);
        }
        let x0 = if chat {
            x + 2 + f.font.width("> ")
        } else {
            x + 4
        };
        let y0 = y + (h - 8) / 2;
        if active {
            self.cursor = self.cursor.min(text.len());
            self.anchor = self.anchor.min(text.len());
            self.input(text, max, kind, f.time);
        }
        let display = |ch: char| if kind == Field::Password { '*' } else { ch };
        let advance = |ch: char| f.font.advance(display(ch));
        let end = if active { self.cursor } else { text.len() };
        let mut start = end;
        let mut space = x + w - x0 - 10;
        for (i, c) in text[..end].char_indices().rev() {
            space -= advance(c);
            if space < 0 {
                break;
            }
            start = i;
        }
        let mut pen = x0;
        let mut pos = start;
        let mut caret = x0;
        for (off, ch) in text[start..].char_indices() {
            let index = start + off;
            let px = advance(ch);
            if pen + px > x + w - 3 {
                break;
            }
            if active && self.selection().contains(&index) {
                f.rect(pen, y0 - 1, px, 10, 0xff364b97);
            }
            let mut buf = [0; 4];
            f.text(display(ch).encode_utf8(&mut buf), pen, y0, 0xe0e0e0);
            if f.mx >= pen + px / 2 {
                pos = index + ch.len_utf8();
            }
            pen += px;
            if index < end {
                caret = pen;
            }
        }
        if clicked {
            self.cursor = pos;
            if !shift() {
                self.anchor = pos;
            }
            self.blink = f.time;
        }
        if active && ((f.time - self.blink) * 10. / 3.) as i32 % 2 == 0 {
            if end == text.len() {
                f.text("_", caret, y0, 0xe0e0e0);
            } else {
                f.rect(caret, y0 - 1, 1, 10, 0xffe0e0e0);
            }
        }
    }
}
