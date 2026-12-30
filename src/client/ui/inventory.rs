use super::*;

#[path = "model.rs"]
mod model;

#[derive(Default)]
pub(super) struct Build {
    cursor: Stack,
    scroll: f32,
    dragging: bool,
}

fn grid(x: i32, y: i32, columns: i32, n: i32) -> (i32, i32) {
    (x + 18 * (n % columns), y + 18 * (n / columns))
}

// Layout indices are protocol slot IDs. In particular slot zero on both
// crafting screens is the output and armor is before the main inventory.
fn slot_position(kind: u8, special: i32, i: i32) -> (i32, i32) {
    if i >= special {
        let n = i - special;
        let base = if kind == 0 {
            31 + 18 * (special / 9)
        } else {
            84
        };
        return if n >= 27 {
            grid(8, base + 58, 9, n - 27)
        } else {
            grid(8, base, 9, n)
        };
    }
    match (kind, i) {
        (0, _) => grid(8, 18, 9, i),
        (1, 0) => (124, 35),
        (1, _) => grid(30, 17, 3, i - 1),
        (2, 0) => (56, 17),
        (2, 1) => (56, 53),
        (2, _) => (116, 35),
        (_, 0) => (144, 36),
        (_, 1..=4) => grid(88, 26, 2, i - 1),
        _ => grid(8, 8, 1, i - 5),
    }
}

impl State {
    pub(super) fn container(&mut self, f: &Frame, p: &Player, opts: &Options) -> Option<Cmd> {
        let creative = self.screen == Screen::Build;
        if escape() || is_key_pressed(opts.keys[6]) || (creative && is_key_pressed(opts.keys[11])) {
            self.screen = Screen::Play;
            return if creative {
                None
            } else {
                Some(Cmd::Act(Action::Close))
            };
        }
        if creative {
            return self.build.draw(f, p);
        }
        let Some(window) = p.window.as_ref() else {
            self.screen = Screen::Play;
            return None;
        };
        let special = window.slots.len() as i32;
        let rows = special / 9;
        let height = if window.kind == 0 {
            114 + rows * 18
        } else {
            166
        };
        let x = f.cx - 88;
        let y = f.cy - height / 2;
        let sheet = &f.containers[window.kind as usize];
        if window.kind == 0 {
            let bottom = rows * 18 + 17;
            f.blit(sheet, x, y, 0, 0, 176, bottom);
            f.blit(sheet, x, y + bottom, 0, 126, 176, 96);
        } else {
            f.blit(sheet, x, y, 0, 0, 176, height);
        }
        let label = 0x404040;
        if window.kind != 3 {
            f.label("Inventory", x + 8, y + height - 94, label);
        }
        match window.kind {
            0 => f.label(&window.title, x + 8, y + 6, label),
            1 => f.label("Crafting", x + 28, y + 6, label),
            2 => {
                f.label("Furnace", x + 60, y + 6, label);
                if window.burn > 0 {
                    let time = (window.burn * 12 / window.fuel.max(1)).clamp(0, 12);
                    f.blit(sheet, x + 56, y + 48 - time, 176, 12 - time, 14, time + 2);
                }
                let cook = window.cook.clamp(0, 200) * 24 / 200;
                f.blit(sheet, x + 79, y + 34, 176, 14, cook + 1, 16);
            }
            _ => {
                f.label("Crafting", x + 86, y + 16, label);
                f.avatar(x + 51, y + 75, p);
            }
        }
        let mut hover = None;
        for i in 0..special + 36 {
            let (dx, dy) = slot_position(window.kind, special, i);
            let stack = window.get(&p.inv, i as i16);
            if f.slot(stack, x + dx, y + dy) {
                hover = Some(i as i16);
            }
        }
        f.stack(p.inv.cursor, f.mx - 8, f.my - 8, 0.);
        let right = is_mouse_button_pressed(MouseButton::Right);
        if f.left || right {
            if !f.over(x, y, 176, height) {
                hover = Some(-999);
            }
            if let Some(slot) = hover {
                return Some(Cmd::Act(Action::Click(slot, right, slot >= 0 && shift())));
            }
        }
        None
    }
}

impl Build {
    fn pick(&mut self, id: u16, right: bool, full: bool) {
        if id == 0 || (!self.cursor.empty() && id != self.cursor.id) {
            self.cursor = Stack::default();
        } else if full {
            self.cursor = Stack::new(id, item::max_stack(id));
        } else if self.cursor.empty() {
            self.cursor = Stack::new(id, 1);
        } else if right {
            self.cursor.take(1);
        } else {
            self.cursor.count = (self.cursor.count + 1).min(item::max_stack(id));
        }
    }

    fn place(&mut self, mut slot: Stack, right: bool) -> Stack {
        if self.cursor.empty() {
            let count = if right {
                (slot.count + 1) / 2
            } else {
                slot.count
            };
            self.cursor = slot.take(count);
        } else if slot.empty() {
            slot = self.cursor.take(if right { 1 } else { self.cursor.count });
        } else if slot.id == self.cursor.id && slot.damage == self.cursor.damage {
            let count = if right { 1 } else { self.cursor.count };
            let room = item::max_stack(slot.id).saturating_sub(slot.count);
            slot.count += self.cursor.take(count.min(room)).count;
        } else {
            std::mem::swap(&mut self.cursor, &mut slot);
        }
        slot
    }

    fn draw(&mut self, f: &Frame, p: &Player) -> Option<Cmd> {
        let x = f.cx - 88;
        let y = f.cy - 104;
        let sheet = &f.containers[4];
        f.blit(sheet, x, y, 0, 0, 176, 208);
        f.center("Build", x + 86, y + 6, 0xffffff);
        let max_rows = item::CREATIVE.len().div_ceil(8).saturating_sub(9);
        if f.left && f.over(x + 155, y + 17, 14, 162) {
            self.dragging = true;
        }
        if !is_mouse_button_down(MouseButton::Left) {
            self.dragging = false;
        }
        if self.dragging {
            self.scroll = ((f.my - y - 25) as f32 / 145.).clamp(0., 1.);
        } else if max_rows > 0 {
            let wheel = mouse_wheel().1;
            if wheel != 0. {
                self.scroll = (self.scroll - wheel.signum() / max_rows as f32).clamp(0., 1.);
            }
        }
        let start = (self.scroll * max_rows as f32).round() as usize * 8;
        f.blit(
            sheet,
            x + 154,
            y + 17 + (145. * self.scroll) as i32,
            0,
            208,
            16,
            16,
        );
        let right = is_mouse_button_pressed(MouseButton::Right);
        let clicked = f.left || right;
        let middle = is_mouse_button_pressed(MouseButton::Middle);
        let mut action = None;
        for i in 0..72 {
            let (dx, dy) = grid(x + 8, y + 18, 8, i);
            let id = item::CREATIVE.get(i as usize + start).copied().unwrap_or(0);
            if f.slot(Stack::new(id, 1), dx, dy) {
                if clicked || middle {
                    self.pick(id, right, shift() || middle);
                }
                if id != 0 {
                    use KeyCode::*;
                    if let Some(index) = [Key1, Key2, Key3, Key4, Key5, Key6, Key7, Key8, Key9]
                        .iter()
                        .position(|k| is_key_pressed(*k))
                    {
                        action = Some(Action::Creative(
                            index,
                            Stack::new(id, if shift() { item::max_stack(id) } else { 1 }),
                        ));
                    }
                }
            }
        }
        for i in 0..9 {
            let slot = p.inv.slots[i];
            if f.slot(slot, x + 8 + i as i32 * 18, y + 184) && clicked {
                let stack = if shift() {
                    Stack::default()
                } else {
                    self.place(slot, right)
                };
                action = Some(Action::Creative(i, stack));
            }
        }
        if clicked && !self.dragging && !f.over(x, y, 176, 208) && !self.cursor.empty() {
            let drop = self.cursor.take(if right { 1 } else { self.cursor.count });
            action = Some(Action::CreativeDrop(drop));
        }
        f.stack(self.cursor, f.mx - 8, f.my - 8, 0.);
        action.map(Cmd::Act)
    }
}

impl Frame<'_> {
    fn slot(&self, stack: Stack, x: i32, y: i32) -> bool {
        self.stack(stack, x, y, 0.);
        let hover = self.over(x - 1, y - 1, 18, 18);
        if hover {
            self.rect(x, y, 16, 16, 0x80ffffff);
        }
        hover
    }

    pub(super) fn stack(&self, stack: Stack, x: i32, y: i32, pop: f32) {
        if stack.empty() {
            return;
        }
        let id = stack.id;
        let scale = vec2(1. / (1. + pop), 1. + pop * 0.5);
        let center = vec2((x + 8) as f32, (y + 12) as f32 - 4. * scale.y);
        if id < 256 && item::solid(id as u8) {
            self.block_scaled(
                id as u8,
                stack.damage as u8,
                center,
                scale * 10.,
                45f32.to_radians(),
                30f32.to_radians(),
            );
        } else {
            let atlas = if id < 256 { &self.terrain } else { &self.items };
            let icon = item::icon(id) as i32;
            let source = Rect::new((icon % 16 * 16) as f32, (icon / 16 * 16) as f32, 16., 16.);
            let pos = center - scale * 8.;
            self.sprite(atlas, pos, scale * 16., source, WHITE);
        }
        if stack.count > 1 {
            let n = stack.count.to_string();
            self.text(&n, x + 17 - self.font.width(&n), y + 9, 0xffffff);
        }
        if stack.damage > 0 {
            let max = item::durability(id) as u32;
            if max == 0 {
                return;
            }
            let worn = (stack.damage as u32).min(max);
            let red = worn * 255 / max;
            let width = 13 - worn * 13 / max;
            self.rect(x + 2, y + 13, 13, 2, 0xff000000);
            self.rect(x + 2, y + 13, 12, 1, 0xff003f00 | ((red / 4) << 16));
            self.rect(
                x + 2,
                y + 13,
                width as i32,
                1,
                0xff000000 | (red << 16) | ((255 - red) << 8),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creative_split_merge_and_swap_keep_the_remainder() {
        let mut build = Build::default();
        assert_eq!(build.place(Stack::new(1, 5), true), Stack::new(1, 2));
        assert_eq!(build.place(Stack::new(1, 63), false), Stack::new(1, 64));
        assert_eq!(build.place(Stack::new(3, 8), false), Stack::new(1, 2));
        assert_eq!(build.cursor, Stack::new(3, 8));
    }

    #[test]
    fn chest_size_moves_hotbar_without_changing_crafting_offsets() {
        assert_eq!(slot_position(0, 27, 54), (8, 143));
        assert_eq!(slot_position(0, 54, 81), (8, 197));
        assert_eq!(slot_position(3, 9, 36), (8, 142));
        assert_eq!(slot_position(1, 10, 37), (8, 142));
    }
}
