use super::{decode, profile_skin, PNG_LIMIT, REFRESH, SKIN_BYTES};
use crate::media::{cache, https, local, worker};
use serde_json::Value;
use std::{
    env, fs,
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
};

pub(super) struct Source {
    requests: SyncSender<String>,
    results: Receiver<(String, Option<Vec<u8>>)>,
}

impl Source {
    pub fn new() -> Self {
        let (requests, names) = mpsc::sync_channel::<String>(32);
        let (images, results) = mpsc::sync_channel(32);
        worker("skins", move || {
            let online = env::var_os("INDEV_OFFLINE").is_none();
            let mode = env::var("INDEV_SKIN_OVERRIDES")
                .unwrap_or_else(|_| "mixed".into())
                .to_ascii_lowercase();
            for name in names {
                let pixels = load(&name, &mode, online);
                if images.send((name, pixels)).is_err() {
                    break;
                }
            }
        });
        Self { requests, results }
    }

    pub fn request(&mut self, name: &str) -> bool {
        self.requests.try_send(name.into()).is_ok()
    }

    pub fn poll(&mut self) -> Option<(String, Option<Vec<u8>>)> {
        self.results.try_recv().ok()
    }
}

fn load(name: &str, mode: &str, online: bool) -> Option<Vec<u8>> {
    if matches!(mode, "local" | "mixed") {
        let path = Path::new("legacyfix/skin").join(format!("{name}.png"));
        if let Some(skin) = local(&path, PNG_LIMIT).and_then(|bytes| decode(&bytes, false)) {
            return Some(skin);
        }
    }
    let api = matches!(mode, "mixed" | "api");
    let dir = if api {
        "cache/skins/mixed"
    } else {
        "cache/skins/mojang"
    };
    let path = Path::new(dir).join(format!("{name}.rgba"));
    let saved = local(&path, SKIN_BYTES).filter(|v| v.len() == SKIN_BYTES);
    if !online
        || saved.is_some()
            && fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|t| t < REFRESH)
    {
        return saved;
    }
    let override_skin = if api {
        https(&format!("https://betacraft.uk/api/skin/{name}"), PNG_LIMIT)
            .and_then(|png| decode(&png, false))
    } else {
        None
    };
    if let Some(skin) = override_skin.or_else(|| mojang(name)) {
        cache(&path, &skin);
        Some(skin)
    } else {
        saved
    }
}

fn json(url: &str) -> Option<Value> {
    serde_json::from_slice(&https(url, 65536)?).ok()
}

fn mojang(name: &str) -> Option<Vec<u8>> {
    let user = json(&format!(
        "https://api.minecraftservices.com/minecraft/profile/lookup/name/{name}"
    ))?;
    let id = user["id"].as_str()?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let profile = json(&format!(
        "https://sessionserver.mojang.com/session/minecraft/profile/{id}"
    ))?;
    let (url, slim) = profile_skin(&profile)?;
    decode(&https(&url, PNG_LIMIT)?, slim)
}
