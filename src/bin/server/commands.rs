use crate::{broadcast, valid_name, Server};
use glam::Vec3;
use indev::{item, Entity, Packet, Stack};
use std::net::IpAddr;

const HELP: &[&str] = &[
    "help, list, say <text>, bite <player>",
    "kick/ban/unban/mute/unmute/op/deop <player>",
    "banip <IP|player>, unbanip <IP>, moderate, broadcast <text>",
    "give [player] <item id> [count], spawn <mob> [count], clearall",
    "tp [player] <destination>, setspawn [player], solid, invincible",
    "time set <ticks>, save, stop",
];

impl Server {
    fn find(&self, name: &str) -> Option<usize> {
        self.clients
            .iter()
            .position(|c| c.player.name.eq_ignore_ascii_case(name))
    }
    fn reply(&mut self, source: Option<usize>, message: impl Into<String>) {
        if let Some(i) = source {
            self.clients[i].message(message);
        } else {
            info!("{}", message.into());
        }
    }
    pub fn receive_chat(&mut self, i: usize, raw: &str) {
        let c = &mut self.clients[i];
        if raw.len() > 512 || raw.chars().any(char::is_control) {
            c.kick("Bad chat message!");
            return;
        }
        let msg = raw.trim();
        if msg.is_empty() {
            return;
        }
        if self.muted.contains(&c.player.name) {
            c.message("&eYou're muted!");
            return;
        }
        if !c.op {
            if c.chatter > 600 {
                return;
            }
            c.chatter += (msg.chars().count() as u32 + 15) * 4;
            if c.chatter > 600 {
                c.chatter = 760;
                c.message("&eToo much chatter! Muted for eight seconds.");
                return;
            }
        }
        if msg.starts_with('/') {
            self.command(Some(i), msg);
            return;
        }
        if self.silenced && !c.op {
            c.message("&eChat is disabled right now!");
            return;
        }
        let text = format!("{}: {msg}", c.player.name);
        self.chat(text);
    }

    pub fn command(&mut self, source: Option<usize>, raw: &str) {
        let line = raw.trim().trim_start_matches('/').trim_start();
        let mut words = line.split_whitespace();
        let Some(command) = words.next() else {
            return;
        };
        let rest = line[command.len()..].trim_start();
        let cmd = command.to_ascii_lowercase();
        let cmd = cmd.as_str();
        let op = source.is_none_or(|i| self.clients[i].op);
        if !op && !matches!(cmd, "help" | "?" | "list" | "say" | "bite") {
            self.reply(source, "You're not a server admin!");
            return;
        }
        if !op && self.silenced && matches!(cmd, "say" | "bite") {
            self.reply(source, "&eChat is disabled right now!");
            return;
        }
        let name = source.map_or_else(
            || "Server".to_owned(),
            |i| self.clients[i].player.name.clone(),
        );
        let arg = words.next().unwrap_or("");
        let second = words.next();
        let target = self.find(arg);
        match cmd {
            "help" | "?" => {
                for line in HELP.iter().take(if op { HELP.len() } else { 1 }) {
                    self.reply(source, *line);
                }
            }
            "list" => {
                let names = self
                    .clients
                    .iter()
                    .map(|c| c.player.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                self.reply(
                    source,
                    format!(
                        "{}/{} online: {names}",
                        self.clients.len(),
                        self.config.max_players
                    ),
                );
            }
            "stop" => self.stopping = true,
            "save" => match self.save() {
                Ok(()) => self.reply(source, "Level saved."),
                Err(e) => self.reply(source, format!("Save failed: {e}")),
            },
            "say" if !rest.is_empty() => self.chat(format!("{name} says {rest}")),
            "broadcast" if !rest.is_empty() => self.chat(format!("&e{rest}")),
            "moderate" => {
                self.silenced = !self.silenced;
                self.chat(
                    if self.silenced {
                        "&eChat has been silenced!"
                    } else {
                        "&eChat has been reenabled!"
                    }
                    .into(),
                );
            }
            "bite" => {
                if let Some(i) = target {
                    self.chat(format!("{name} bit {}!", self.clients[i].player.name));
                } else {
                    self.reply(source, "No such player");
                }
            }
            "kick" => {
                if let Some(i) = target {
                    self.clients[i].kick("Kicked by an admin");
                } else {
                    self.reply(source, "No such player");
                }
            }
            "banip" | "unbanip" => {
                let Some(ip) = arg
                    .parse::<IpAddr>()
                    .ok()
                    .or_else(|| target.map(|i| self.clients[i].link.ip))
                else {
                    self.reply(source, "Expected an IP address or connected player");
                    return;
                };
                let ban = cmd == "banip";
                if let Err(e) = self.ip_bans.set(&ip.to_string(), ban) {
                    self.reply(source, format!("Failed to save IP bans: {e}"));
                    return;
                }
                if ban {
                    for c in &mut self.clients {
                        if c.link.ip == ip {
                            c.kick("Your IP address is banned from this server!");
                        }
                    }
                }
                self.reply(source, format!("{cmd} {ip}"));
            }
            "op" | "deop" | "ban" | "unban" | "mute" | "unmute" => {
                if !valid_name(arg) {
                    self.reply(source, "Expected a valid player name");
                    return;
                }
                let enabled = matches!(cmd, "op" | "ban" | "mute");
                let list = match cmd {
                    "op" | "deop" => &mut self.ops,
                    "ban" | "unban" => &mut self.bans,
                    _ => &mut self.muted,
                };
                if let Err(e) = list.set(arg, enabled) {
                    self.reply(source, format!("Failed to save list: {e}"));
                    return;
                }
                if let Some(i) = target {
                    let c = &mut self.clients[i];
                    match cmd {
                        "op" | "deop" => {
                            c.op = enabled && (self.config.remote_ops || c.link.ip.is_loopback());
                            if !c.op {
                                c.invincible = false;
                                c.solid = false;
                            }
                            c.link.send(&Packet::UserType(if c.op { 100 } else { 0 }));
                            if enabled && !c.op {
                                self.reply(
                                    source,
                                    "Remote operators disabled in server.properties",
                                );
                            }
                        }
                        "ban" => c.kick("You are banned from this server!"),
                        "mute" => c.message("&eYou have been muted."),
                        "unmute" => c.message("&eYou are no longer muted."),
                        _ => (),
                    }
                }
                self.reply(source, format!("{cmd} {arg}"));
            }
            "setspawn" => {
                let Some(i) = (if arg.is_empty() { source } else { target }) else {
                    self.reply(source, "Specify a connected player");
                    return;
                };
                let p = &self.clients[i].player;
                let pos = p.pos.floor().as_ivec3();
                if !self.world.contains(pos) {
                    self.reply(source, "Spawn must be inside the level");
                    return;
                }
                self.world.spawn = pos;
                self.world.spawn_yaw = p.yaw;
                broadcast(&mut self.clients, None, Packet::Spawn(pos));
                self.reply(source, format!("Spawn set to {pos}"));
            }
            "teleport" | "tp" => {
                let (Some(from), Some(to)) = (if let Some(other) = second {
                    (target, self.find(other))
                } else {
                    (source, target)
                }) else {
                    self.reply(source, "Usage: tp [player] <destination player>");
                    return;
                };
                let p = &self.clients[to].player;
                let (pos, yaw, pitch) = (p.pos, p.yaw, p.pitch);
                self.clients[from].teleport(pos, yaw, pitch);
                self.reply(source, "Teleported.");
            }
            "solid" | "invincible" => {
                let Some(i) = (if arg.is_empty() { source } else { target }) else {
                    self.reply(source, "Specify a connected player");
                    return;
                };
                let c = &mut self.clients[i];
                let state = if cmd == "solid" {
                    &mut c.solid
                } else {
                    &mut c.invincible
                };
                *state = !*state;
                let text = format!("{cmd}: {}", *state);
                self.reply(source, text);
            }
            "give" | "i" => {
                let (who, id, count) = if arg.parse::<u16>().is_ok() && source.is_some() {
                    (source, arg, second)
                } else {
                    (target, second.unwrap_or(""), words.next())
                };
                let (Some(i), Ok(id), Ok(count)) =
                    (who, id.parse::<u16>(), count.unwrap_or("1").parse::<u8>())
                else {
                    self.reply(source, "Usage: give [player] <item id> [count]");
                    return;
                };
                if !matches!(id,1..=62|256..=321) || !(1..=64).contains(&count) {
                    self.reply(source, "Invalid item or quantity (1-64)");
                    return;
                }
                let c = &mut self.clients[i];
                let mut left = count;
                while left > 0 {
                    let take = left.min(item::max_stack(id));
                    let excess = c.player.inv.add(Stack::new(id, take));
                    if !excess.empty() {
                        let mut e = Entity::new(1, c.player.pos + Vec3::Y);
                        e.stack = excess;
                        self.world.spawn_entity(e);
                    }
                    left -= take;
                }
                self.reply(source, format!("Gave {count} of item {id}"));
            }
            "spawn" => {
                let kind = match arg.to_ascii_lowercase().as_str() {
                    "pig" => 90,
                    "sheep" => 91,
                    "creeper" => 50,
                    "skeleton" => 51,
                    "spider" => 52,
                    "giant" => 53,
                    "zombie" => 54,
                    "arrow" => 10,
                    "primedtnt" | "tnt" => 20,
                    _ => {
                        self.reply(source,"Unknown entity (Pig, Sheep, Creeper, Skeleton, Spider, Giant, Zombie, Arrow, PrimedTnt)");
                        return;
                    }
                };
                let Some(count) = second
                    .unwrap_or("1")
                    .parse::<u8>()
                    .ok()
                    .filter(|n| (1..=64).contains(n))
                else {
                    self.reply(source, "Quantity must be 1-64");
                    return;
                };
                let pos = source.map_or_else(
                    || self.world.spawn_position(),
                    |i| self.clients[i].player.pos,
                );
                for _ in 0..count {
                    self.world.spawn_entity(Entity::new(kind, pos));
                }
                self.reply(source, format!("Spawned {arg} ({count})"));
            }
            "time" => {
                let Some(value) = second.unwrap_or(arg).parse::<i32>().ok() else {
                    self.reply(source, "Usage: time set <ticks>");
                    return;
                };
                self.world.time = value.rem_euclid(24000);
                broadcast(
                    &mut self.clients,
                    None,
                    Packet::Time(self.world.time, self.world.sky_light()),
                );
                self.reply(source, format!("Set time to {}", self.world.time));
            }
            "clearall" => {
                self.world.entities.clear();
                self.reply(source, "Cleared all entities.");
            }
            _ => self.reply(
                source,
                "Unknown command! For a list of commands, type /help.",
            ),
        }
    }
}
