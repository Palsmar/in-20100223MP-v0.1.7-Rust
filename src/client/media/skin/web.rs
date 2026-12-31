use super::{decode, profile_skin};
use macroquad::file::load_file;
use serde_json::Value;
use std::{future::Future, pin::Pin};

type Lookup = Pin<Box<dyn Future<Output = (String, Option<Vec<u8>>)>>>;

pub(super) struct Source {
    pending: Vec<Lookup>,
}

impl Source {
    pub fn new() -> Self {
        Self { pending: vec![] }
    }

    pub fn request(&mut self, name: &str) -> bool {
        // Retry on a later frame rather than flooding the profile service on join.
        if self.pending.len() >= 4 {
            return false;
        }
        let name = name.to_owned();
        self.pending.push(Box::pin(async move {
            let pixels = load(&name).await;
            (name, pixels)
        }));
        true
    }

    pub fn poll(&mut self) -> Option<(String, Option<Vec<u8>>)> {
        for (i, lookup) in self.pending.iter_mut().enumerate() {
            if let Some(result) = crate::web::poll(lookup.as_mut()) {
                drop(self.pending.swap_remove(i));
                return Some(result);
            }
        }
        None
    }
}

async fn load(name: &str) -> Option<Vec<u8>> {
    // Mojang's profile endpoints don't allow cross-origin browser requests.
    // PlayerDB exposes the same textures property; fetch the PNG from Mojang.
    let url = format!("https://playerdb.co/api/player/minecraft/{name}");
    let bytes = load_file(&url).await.ok()?;
    if bytes.len() > 65536 {
        return None;
    }
    let response: Value = serde_json::from_slice(&bytes).ok()?;
    let player = &response["data"]["player"];
    if !player["username"].as_str()?.eq_ignore_ascii_case(name) {
        return None;
    }
    let (url, slim) = profile_skin(player)?;
    decode(&load_file(&url).await.ok()?, slim)
}
