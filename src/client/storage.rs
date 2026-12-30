//! The level menu and the game loop issue one storage request at a time.
//! Relative names are IndexedDB keys. An absolute name denotes a local file
//! chosen for import or download, never a request to overwrite a browser save.
use indev::{save, Player, World};
use macroquad::prelude::next_frame;
use std::io;
use std::path::{Path, PathBuf};

#[link(wasm_import_module = "env")]
extern "C" {
    fn indev_world_list();
    fn indev_world_pick(max_size: usize);
    fn indev_world_load(name: *const u8, len: usize);
    fn indev_world_save(name: *const u8, len: usize, data: *const u8, size: usize);
    fn indev_world_result() -> i32;
    fn indev_world_copy(dest: *mut u8);
}

fn poll() -> Option<io::Result<Vec<u8>>> {
    // Zero = pending; otherwise +/- (byte count + 1), including empty results.
    let status = unsafe { indev_world_result() };
    if status == 0 {
        return None;
    }
    let size = status.unsigned_abs() as usize - 1;
    let mut bytes = Vec::with_capacity(size);
    // JS retains the completed result and copies exactly `size` bytes, with
    // no intervening await or callback into Wasm that could change the result.
    unsafe {
        indev_world_copy(bytes.as_mut_ptr());
        bytes.set_len(size);
    }
    Some(if status < 0 {
        Err(io::Error::other(
            String::from_utf8_lossy(&bytes).into_owned(),
        ))
    } else {
        Ok(bytes)
    })
}

async fn result() -> io::Result<Vec<u8>> {
    loop {
        if let Some(result) = poll() {
            return result;
        }
        next_frame().await;
    }
}

pub enum Browse {
    List,
    Import,
}

impl Browse {
    pub fn start(self) -> Self {
        unsafe {
            match self {
                Self::List => indev_world_list(),
                Self::Import => indev_world_pick(save::MAX_LEVEL_BYTES),
            }
        }
        self
    }

    pub fn poll(&self) -> Option<io::Result<Vec<PathBuf>>> {
        poll().map(|bytes| Ok(serde_json::from_slice(&bytes?)?))
    }
}

pub async fn save(path: &Path, world: &World, player: &Player) -> io::Result<()> {
    {
        let bytes = save::encode(world, Some(player))?;
        let name = path.as_os_str().as_encoded_bytes();
        // JS snapshots the data before this call returns.
        unsafe { indev_world_save(name.as_ptr(), name.len(), bytes.as_ptr(), bytes.len()) };
    }
    result().await.map(|_| ())
}

pub async fn load(path: &Path) -> io::Result<(World, Option<Player>)> {
    let name = path.as_os_str().as_encoded_bytes();
    unsafe { indev_world_load(name.as_ptr(), name.len()) };
    save::decode(&result().await?)
}
