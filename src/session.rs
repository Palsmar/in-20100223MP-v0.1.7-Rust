//! HTTPS is confined to background asset and login workers. The server address
//! supplied by the player is never the destination of a session-token request.
use curl::easy::{Easy, List};
use serde_json::{json, Value};
use std::{env, io, time::Duration};

const MOJANG: &str = "https://sessionserver.mojang.com/session/minecraft";
fn request(url: &str, body: Option<&[u8]>, limit: usize) -> Result<(u32, Vec<u8>), curl::Error> {
    let mut client = Easy::new();
    client.url(url)?;
    client.connect_timeout(Duration::from_secs(3))?;
    client.timeout(Duration::from_secs(8))?;
    client.follow_location(false)?;
    client.useragent("Indev/0.1.7")?;
    if let Some(data) = body {
        let mut headers = List::new();
        headers.append("Content-Type: application/json")?;
        client.http_headers(headers)?;
        client.post_fields_copy(data)?;
    }
    let mut bytes = Vec::new();
    {
        let mut transfer = client.transfer();
        transfer.write_function(|chunk| {
            if chunk.len() > limit - bytes.len() {
                return Ok(0);
            }
            bytes.extend_from_slice(chunk);
            Ok(chunk.len())
        })?;
        transfer.perform()?;
    }
    Ok((client.response_code()?, bytes))
}

pub fn https(url: &str, limit: usize) -> Option<Vec<u8>> {
    if !url.starts_with("https://") {
        return None;
    }
    match request(url, None, limit) {
        Ok((200, bytes)) => Some(bytes),
        _ => None,
    }
}

fn hex(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_hexdigit())
}
fn profile_id(id: &str) -> bool {
    id.len() == 32 && hex(id)
}

/// LegacyFix routes joinserver.jsp to Mojang's modern JSON endpoint. The
/// protocol-8 challenge is already a hex string and is sent verbatim.
pub(crate) fn join(challenge: &str) -> io::Result<()> {
    if !(1..=40).contains(&challenge.len()) || !hex(challenge) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid server challenge",
        ));
    }
    let profile = env::var("INDEV_PROFILE_ID")
        .unwrap_or_default()
        .replace('-', "");
    let token = env::var("INDEV_ACCESS_TOKEN").unwrap_or_default();
    if !profile_id(&profile) || token.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Online-mode server requires INDEV_PROFILE_ID and INDEV_ACCESS_TOKEN",
        ));
    }
    let data = json!({"serverId":challenge,"selectedProfile":profile,"accessToken":token});
    let url = format!("{MOJANG}/join");
    match request(&url, Some(&serde_json::to_vec(&data)?), 16384) {
        Ok((204, _)) => Ok(()),
        Ok((401 | 403, _)) => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Minecraft session expired or invalid",
        )),
        _ => Err(io::Error::other(
            "Could not join via the Minecraft session service",
        )),
    }
}
fn matches_player(name: &str, response: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(response) else {
        return false;
    };
    value["name"]
        .as_str()
        .is_some_and(|verified| verified.eq_ignore_ascii_case(name))
        && value["id"].as_str().is_some_and(profile_id)
}

pub fn has_joined(name: &str, challenge: u128) -> bool {
    if !(2..=16).contains(&name.len())
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return false;
    }
    let url = format!("{MOJANG}/hasJoined?username={name}&serverId={challenge:x}");
    https(&url, 65536).is_some_and(|response| matches_player(name, &response))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_must_match_the_claimed_player_and_include_a_profile() {
        let profile = br#"{"name":"Steve","id":"123456781234123412341234567890ab"}"#;
        assert!(matches_player("steve", profile));
        assert!(!matches_player("Alex", profile));
        assert!(!matches_player("Steve", br#"{"name":"Steve"}"#));
        assert!(!matches_player("Steve", b""));
    }
}
