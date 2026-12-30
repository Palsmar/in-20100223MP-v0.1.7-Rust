use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

// Miniquad checks this against the JS plugin version before starting the game.
#[no_mangle]
pub extern "C" fn indev_crate_version() -> u32 {
    1
}

#[link(wasm_import_module = "env")]
extern "C" {
    fn indev_read_settings(key: u32, data: *mut u8, capacity: usize) -> usize;
    fn indev_write_settings(key: u32, data: *const u8, len: usize) -> bool;
    fn indev_download_map(data: *const u8, len: usize);
    fn indev_lost_lock() -> bool;
}

// Like Macroquad's executor, advance frame-based futures once per animation frame.
pub fn poll<F: Future + ?Sized>(future: Pin<&mut F>) -> Option<F::Output> {
    match future.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Pending => None,
        Poll::Ready(value) => Some(value),
    }
}

pub enum Settings {
    Options,
    Servers,
}

impl Settings {
    pub fn read(self) -> Option<String> {
        // Includes five bookmarks with 255-character UTF-8 URLs and display names.
        let mut buffer = vec![0; 8192];
        let len = unsafe { indev_read_settings(self as u32, buffer.as_mut_ptr(), buffer.len()) };
        buffer.truncate(len);
        String::from_utf8(buffer).ok()
    }

    pub fn write(self, text: &str) -> std::io::Result<()> {
        if unsafe { indev_write_settings(self as u32, text.as_ptr(), text.len()) } {
            Ok(())
        } else {
            Err(std::io::Error::other("Browser storage unavailable"))
        }
    }
}

pub fn download_map(png: &[u8]) {
    unsafe { indev_download_map(png.as_ptr(), png.len()) }
}

pub fn lost_pointer_lock() -> bool {
    unsafe { indev_lost_lock() }
}
