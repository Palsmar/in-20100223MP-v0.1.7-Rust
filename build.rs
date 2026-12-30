use serde_json::Value;
use sha1::{Digest, Sha1};
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_CLIENT").is_none() {
        return;
    }
    let root = PathBuf::from("original-sounds");
    println!("cargo:rerun-if-changed={}", root.display());
    let index: Value =
        serde_json::from_slice(&fs::read(root.join("20100212.json")).unwrap()).unwrap();
    let mut effects = String::from("const EFFECTS: &[(&str, &[u8])] = &[\n");
    let mut music = String::from("const MUSIC: &[&[u8]] = &[\n");
    for group in ["objects", "custom"] {
        for (name, entry) in index[group].as_object().unwrap() {
            // Legacy sound/ entries duplicate the newsound/ step variants.
            let is_music = name.starts_with("music/");
            if !is_music && !name.starts_with("newsound/") {
                continue;
            }
            let hash = entry["hash"].as_str().unwrap();
            assert!(hash.len() == 40 && hash.bytes().all(|c| c.is_ascii_hexdigit()));
            let path = root.join("objects").join(&hash[..2]).join(hash);
            if is_music && !path.exists() {
                continue;
            }
            let data =
                fs::read(&path).unwrap_or_else(|e| panic!("{name} ({}): {e}", path.display()));
            assert_eq!(
                format!("{:x}", Sha1::digest(&data)),
                hash,
                "Corrupt audio: {name}"
            );
            let include = format!("include_bytes!({:?})", path.canonicalize().unwrap());
            if is_music {
                music.push_str(&format!("{include},\n"));
            } else {
                let key = name
                    .strip_prefix("newsound/")
                    .unwrap()
                    .strip_suffix(".ogg")
                    .unwrap()
                    .trim_end_matches(|c: char| c.is_ascii_digit())
                    .replace('/', ".");
                effects.push_str(&format!("({key:?}, {include}),\n"));
            }
        }
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("sounds.rs"), format!("{effects}];\n{music}];\n")).unwrap();
}
