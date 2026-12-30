pub mod entity;
pub mod game;
pub mod generation;
pub mod item;
pub mod network;
mod physics;
pub mod protocol;
pub mod save;
#[cfg(not(target_arch = "wasm32"))]
pub mod session;
pub mod world;

pub use entity::{Entity, Player};
pub use game::{Action, Event};
pub use generation::GenOptions;
pub use item::{Container, Inventory, Stack, Window};
pub use physics::Hit;
pub use protocol::Packet;
pub use world::World;

pub fn unix_time() -> std::time::Duration {
    #[cfg(target_arch = "wasm32")]
    {
        // Miniquad's browser clock is Date.now() in seconds.
        #[link(wasm_import_module = "env")]
        extern "C" {
            fn now() -> f64;
        }
        std::time::Duration::from_secs_f64(unsafe { now() })
    }
    #[cfg(not(target_arch = "wasm32"))]
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
}
