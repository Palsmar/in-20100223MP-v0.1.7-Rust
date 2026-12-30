use macroquad::{input::utils, miniquad, prelude::*};

pub struct WindowInput {
    subscriber: usize,
    pub focused: bool,
    pub grabbed: bool,
    lost_focus: bool,
    center_pending: bool,
    #[cfg(target_os = "linux")]
    pointer: Option<x11::Pointer>,
}

// Miniquad reports X11 FocusOut/FocusIn and Win32 WM_ACTIVATE through
// these events. A quick switch away and back can arrive in one frame.
impl miniquad::EventHandler for WindowInput {
    fn update(&mut self) {}
    fn draw(&mut self) {}

    fn window_minimized_event(&mut self) {
        self.focused = false;
        self.lost_focus = true;
    }

    fn window_restored_event(&mut self) {
        self.focused = true;
    }
}

impl WindowInput {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            pointer: x11::Pointer::open(),
            subscriber: utils::register_input_subscriber(),
            focused: true,
            grabbed: false,
            lost_focus: false,
            center_pending: false,
        }
    }

    pub fn begin_frame(&mut self) -> bool {
        self.lost_focus = false;
        utils::repeat_all_miniquad_input(self, self.subscriber);
        #[cfg(target_arch = "wasm32")]
        if crate::web::lost_pointer_lock() && self.grabbed {
            self.lost_focus = true;
        }
        if self.lost_focus || !self.focused {
            clear_input_queue();
        }
        self.lost_focus || !self.focused
    }

    pub fn mouse_counts(&self) -> Vec2 {
        #[cfg(target_os = "linux")]
        if let Some(pointer) = &self.pointer {
            return pointer.motion();
        }
        let (w, h) = miniquad::window::screen_size();
        mouse_delta_position() * vec2(w, h) * (-0.5)
    }

    pub fn capture(&mut self, playing: bool) {
        let grab = self.focused && playing;
        if grab != self.grabbed {
            self.grabbed = grab;
            #[cfg(target_os = "linux")]
            if let Some(pointer) = &self.pointer {
                pointer.listen(grab);
            }
            set_cursor_grab(grab);
            show_mouse(!grab);
            self.center_pending = !grab;
        }
        if self.focused && self.center_pending {
            self.center_pending = false;
            #[cfg(any(target_os = "linux", windows))]
            let (w, h) = miniquad::window::screen_size();
            #[cfg(target_os = "linux")]
            if let Some(pointer) = &self.pointer {
                pointer.center((w / 2.) as i16, (h / 2.) as i16);
            }
            #[cfg(windows)]
            center(w as i32 / 2, h as i32 / 2);
        }
    }
}

pub fn degrees_per_count(slider: f32) -> f32 {
    // Indev MP's GameRenderer applies the slider transform twice before
    // Entity.interpolateTurn converts the scaled mouse counts to degrees.
    let sensitivity = slider * 0.6 + 0.2;
    let factor = sensitivity * 0.6 + 0.2;
    factor * factor * factor * 8.0 * 0.15
}

#[cfg(windows)]
fn center(x: i32, y: i32) {
    #[link(name = "user32")]
    extern "system" {
        fn GetFocus() -> isize;
        fn ClientToScreen(window: isize, point: *mut [i32; 2]) -> i32;
        fn SetCursorPos(x: i32, y: i32) -> i32;
    }
    // SAFETY: GetFocus is local to this UI thread. POINT is two LONGs.
    unsafe {
        let window = GetFocus();
        let mut point = [x, y];
        if window != 0 && ClientToScreen(window, &mut point) != 0 {
            SetCursorPos(point[0], point[1]);
        }
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use glam::Vec2;
    use x11rb::{
        connection::Connection,
        protocol::{
            xinput::{self, ConnectionExt as _},
            xproto::ConnectionExt as _,
            Event,
        },
        rust_connection::RustConnection,
    };

    // Miniquad receives raw motion from both the slave and master devices.
    // Xorg can additionally send the master event twice to the connection
    // holding XGrabPointer. Subscribe to masters on a non-grabbing connection,
    // rather than dividing deltas by a device/server-dependent constant.
    pub struct Pointer {
        conn: RustConnection,
        root: u32,
    }

    impl Pointer {
        pub fn open() -> Option<Self> {
            let (conn, screen) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots[screen].root;
            let version = conn.xinput_xi_query_version(2, 1).ok()?.reply().ok()?;
            // XI 2.1 delivers raw events to clients other than the grab owner.
            ((version.major_version, version.minor_version) >= (2, 1))
                .then_some(Self { conn, root })
        }

        pub fn listen(&self, grab: bool) {
            let mask = xinput::EventMask {
                deviceid: xinput::Device::ALL_MASTER.into(),
                mask: if grab {
                    vec![xinput::XIEventMask::RAW_MOTION]
                } else {
                    Vec::new()
                },
            };
            if let Ok(cookie) = self.conn.xinput_xi_select_events(self.root, &[mask]) {
                let _ = cookie.check();
            }
            // Discard any motion queued during a screen switch.
            self.motion();
        }

        pub fn motion(&self) -> Vec2 {
            let mut delta = Vec2::ZERO;
            while let Ok(Some(event)) = self.conn.poll_for_event() {
                if let Event::XinputRawMotion(event) = event {
                    let mask = event.valuator_mask.first().copied().unwrap_or(0);
                    let mut values = event.axisvalues_raw.iter();
                    for axis in 0..2 {
                        if mask & (1 << axis) != 0 {
                            if let Some(v) = values.next() {
                                delta[axis] +=
                                    (v.integral as f64 + v.frac as f64 / 4294967296.) as f32;
                            }
                        }
                    }
                }
            }
            delta
        }

        pub fn center(&self, x: i16, y: i16) {
            let Ok(reply) = self.conn.get_input_focus() else {
                return;
            };
            let Ok(focus) = reply.reply() else { return };
            if focus.focus > 1 {
                let _ = self
                    .conn
                    .warp_pointer(x11rb::NONE, focus.focus, 0, 0, 0, 0, x, y);
                let _ = self.conn.flush();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn java_mouse_turns_from_slider_values() {
        for (slider, degrees) in [(0., 3.93216), (0.3, 9.40833024), (0.5, 15.), (1., 37.73184)] {
            assert!((super::degrees_per_count(slider) * 100. - degrees).abs() < 0.0001);
        }
    }
}
