use indev::{generation, save, GenOptions, World};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

const HELP: &str = "Indev multiplayer server (protocol 8)
Usage: server [nogui | --gui] [--dir PATH] [--properties FILE] [options]
  --gui                 Open stats, player list and command console (desktop builds)
  nogui                 Terminal only (automatic without a display)
  --dir PATH            Server working directory (created if missing)
  --properties FILE     Properties relative to server directory [server.properties]
  --bind IP             Listen on this address [127.0.0.1]
  --port PORT           TCP and WebSocket port, 0 chooses an available port [25565]
  --world NAME          Level in saves/ [world]
  --seed SEED           Numeric or text seed for a new level
  --max-players N       Concurrent player limit [16]
  --password PASS       Require this protocol-8 password (prefer properties)
  --allow-offline       Permit unprotected non-loopback connections
  --set KEY=VALUE       Override any server property for this run
  -h, --help            Print help and exit

Type help at the console for commands; stop saves and exits. EOF is not stop.
Set online-mode=true for Mojang session verification. Offline names are
unverified and protocol-8 server passwords travel in clear text.
Use trusted networks only. Remote operators require allow-remote-ops=true.
The server writes these defaults if the properties file does not exist:";

const DEFAULTS: &str = "# Indev server properties
server-ip=127.0.0.1
port=25565
# Comma-separated exact browser origins; leave empty to disable WebSockets.
websocket-origins=http://127.0.0.1:8080,http://localhost:8080
server-name=Minecraft Server
motd=Welcome to my Minecraft Server!
max-players=16
max-connections=3
admin-slot=false
online-mode=false
password-required=false
password=-
allow-insecure-offline=false
allow-remote-ops=false
voicechat-enabled=false
pvp=true
spawn-protection=true
allow-reviving=true
keep-inventory=true
spawn-animals=true
spawn-mobs=true
tile-physics=true
mob-griefing=true
daynight-cycle=true
# 0 peaceful, 1 easy, 2 normal, 3 hard
difficulty=1
autosaving=true
# ticks (20 per second)
autosave-time=1200
do-level-backups=false
level-name=world
level-seed=
survival-level=true
# 0 small, 1 normal, 2 huge
level-size=1
# 0 inland, 1 island, 2 floating, 3 flat
level-type=0
# 0 normal, 1 hell, 2 paradise, 3 woods
level-theme=0
# 0 square, 1 long, 2 deep
level-shape=0
";

pub struct Config {
    pub address: SocketAddr,
    pub websocket_origins: Arc<[String]>,
    pub name: String,
    pub motd: String,
    pub max_players: usize,
    pub max_connections: usize,
    pub admin_slot: bool,
    pub online: bool,
    pub password: Option<String>,
    pub remote_ops: bool,
    pub voice: bool,
    pub protection: bool,
    pub revive: bool,
    pub autosave: Option<u64>,
    pub backups: bool,
    pub level: String,
    options: GenOptions,
    props: Properties,
}

fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.into())
}

#[derive(Default)]
struct Properties(BTreeMap<String, String>);

impl Properties {
    fn parse(&mut self, data: &str) -> io::Result<()> {
        for (i, line) in data.lines().enumerate() {
            let line = line.trim_start();
            if line.is_empty() || line.starts_with(['#', '!']) {
                continue;
            }
            let (key, value) = line
                .split_once(['=', ':'])
                .ok_or_else(|| invalid(format!("Expected key=value on line {}", i + 1)))?;
            // java.util.Properties escapes delimiters in IP addresses, names and messages.
            let mut chars = value.trim_start().chars();
            let mut text = String::new();
            while let Some(c) = chars.next() {
                if c != '\\' {
                    text.push(c);
                    continue;
                }
                match chars.next() {
                    Some('u') => {
                        let hex: String = chars.by_ref().take(4).collect();
                        let ch = u32::from_str_radix(&hex, 16)
                            .ok()
                            .filter(|_| hex.len() == 4)
                            .and_then(char::from_u32)
                            .ok_or_else(|| invalid("Invalid Unicode escape"))?;
                        text.push(ch);
                    }
                    Some('t') => text.push('\t'),
                    Some('r') => text.push('\r'),
                    Some('n') => text.push('\n'),
                    Some(c) => text.push(c),
                    None => return Err(invalid("Unterminated property escape")),
                }
            }
            self.0.insert(key.trim().to_owned(), text);
        }
        Ok(())
    }

    fn get<T: FromStr>(&self, key: &str) -> io::Result<T> {
        self.0[key]
            .trim()
            .parse()
            .map_err(|_| invalid(format!("Invalid property: {key}")))
    }
    fn flag(&self, key: &str) -> io::Result<bool> {
        self.0[key]
            .trim()
            .to_ascii_lowercase()
            .parse()
            .map_err(|_| invalid(format!("Expected true or false for {key}")))
    }
    fn number<T: FromStr + PartialOrd>(&self, key: &str, min: T, max: T) -> io::Result<T> {
        let n = self.get(key)?;
        if n < min || n > max {
            return Err(invalid(format!("{key} out of range")));
        }
        Ok(n)
    }
}

impl Config {
    pub fn from_args() -> io::Result<Option<(Self, bool)>> {
        let mut args = env::args().skip(1);
        let mut gui = cfg!(feature = "client")
            && (cfg!(any(target_os = "windows", target_os = "macos"))
                || env::var_os("DISPLAY").is_some());
        let mut overrides = Vec::new();
        let mut dir = PathBuf::from(".");
        let mut file = PathBuf::from("server.properties");
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| invalid(format!("Missing value for {arg}")))
            };
            let (key, v) = match arg.as_str() {
                "--help" | "-h" => {
                    println!("{HELP}\n\n{DEFAULTS}");
                    return Ok(None);
                }
                "nogui" | "--nogui" => {
                    gui = false;
                    continue;
                }
                "--gui" if cfg!(feature = "client") => {
                    gui = true;
                    continue;
                }
                "--gui" => return Err(invalid("Rebuild with the client feature to use --gui")),
                "--dir" => {
                    dir = value()?.into();
                    continue;
                }
                "--properties" => {
                    file = value()?.into();
                    continue;
                }
                "--bind" => ("server-ip", value()?),
                "--port" => ("port", value()?),
                "--world" => ("level-name", value()?),
                "--seed" => ("level-seed", value()?),
                "--max-players" => ("max-players", value()?),
                "--password" => {
                    overrides.push(("password-required".to_owned(), "true".to_owned()));
                    ("password", value()?)
                }
                "--allow-offline" => ("allow-insecure-offline", "true".into()),
                "--set" => {
                    let pair = value()?;
                    let (key, v) = pair
                        .split_once('=')
                        .ok_or_else(|| invalid("Expected --set KEY=VALUE"))?;
                    overrides.push((key.to_owned(), v.to_owned()));
                    continue;
                }
                _ => return Err(invalid(format!("Unknown argument {arg}; see --help"))),
            };
            overrides.push((key.into(), v));
        }
        fs::create_dir_all(&dir)?;
        env::set_current_dir(dir)?;
        let mut props = Properties::default();
        props.parse(DEFAULTS)?;
        match fs::read_to_string(&file) {
            Ok(text) => props.parse(&text)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::write(file, DEFAULTS)?,
            Err(e) => return Err(e),
        }
        for (key, value) in overrides {
            if !props.0.contains_key(&key) {
                return Err(invalid(format!("Unknown property {key}")));
            }
            props.0.insert(key, value);
        }
        Self::new(props).map(|config| Some((config, gui)))
    }

    fn new(props: Properties) -> io::Result<Self> {
        let online = props.flag("online-mode")?;
        let ip: IpAddr = match props.0["server-ip"].trim() {
            "" | "localhost" => IpAddr::from([127, 0, 0, 1]),
            _ => props.get("server-ip")?,
        };
        let password = if props.flag("password-required")? {
            let pass = &props.0["password"];
            if pass.trim().is_empty() || pass == "-" || pass.len() > 256 {
                return Err(invalid(
                    "Set a nonempty password other than '-' (maximum 256 bytes)",
                ));
            }
            Some(pass.clone())
        } else {
            None
        };
        if !ip.is_loopback()
            && !online
            && password.is_none()
            && !props.flag("allow-insecure-offline")?
        {
            return Err(invalid("Non-loopback bind requires online-mode=true, a server password, or explicit --allow-offline"));
        }
        let level = props.0["level-name"].trim().to_owned();
        if level.is_empty()
            || level == "."
            || level == ".."
            || level.contains(['/', '\\', ':'])
            || level.len() > 128
        {
            return Err(invalid("level-name must be a single filename"));
        }
        let text = props.0["level-seed"].trim();
        let seed = if text.is_empty() {
            now().as_nanos() as u64
        } else {
            text.parse::<i64>().unwrap_or_else(|_| {
                text.encode_utf16()
                    .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
                    as i64
            }) as u64
        };
        let options = GenOptions {
            seed,
            survival: props.flag("survival-level")?,
            kind: props.number("level-type", 0, 3)?,
            size: props.number("level-size", 0, 2)?,
            shape: props.number("level-shape", 0, 2)?,
            theme: props.number("level-theme", 0, 3)?,
        };
        let autosave = if props.flag("autosaving")? {
            Some(props.number("autosave-time", 1, u64::MAX)?)
        } else {
            None
        };
        Ok(Self {
            address: SocketAddr::new(ip, props.get("port")?),
            websocket_origins: props.0["websocket-origins"]
                .split(',')
                .map(str::trim)
                .filter(|origin| !origin.is_empty())
                .map(str::to_owned)
                .collect(),
            name: props.get("server-name")?,
            motd: props.get("motd")?,
            max_players: props.number("max-players", 1, 256)?,
            max_connections: props.number("max-connections", 1, 256)?,
            admin_slot: props.flag("admin-slot")?,
            online,
            password,
            remote_ops: props.flag("allow-remote-ops")?,
            voice: props.flag("voicechat-enabled")?,
            protection: props.flag("spawn-protection")?,
            revive: props.flag("allow-reviving")?,
            autosave,
            backups: props.flag("do-level-backups")?,
            level,
            options,
            props,
        })
    }

    fn level_path(&self) -> PathBuf {
        Path::new("saves").join(format!("{}.mclevel", self.level))
    }
    fn players(&self) -> PathBuf {
        Path::new("saves").join(&self.level).join("players")
    }

    pub fn player_path(&self, name: &str) -> io::Result<PathBuf> {
        let filename = format!("{name}.dat");
        let dir = self.players();
        // Reuse Java saves even when a player changes the casing of their name.
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(&filename)
            {
                return Ok(entry.path());
            }
        }
        Ok(dir.join(filename))
    }

    pub fn load(&self) -> io::Result<World> {
        let p = &self.props;
        let difficulty = p.number("difficulty", 0, 3)?;
        let physics = p.flag("tile-physics")?;
        let mob_griefing = p.flag("mob-griefing")?;
        let spawn_animals = p.flag("spawn-animals")?;
        let spawn_mobs = p.flag("spawn-mobs")?;
        let day_cycle = p.flag("daynight-cycle")?;
        let keep_inventory = p.flag("keep-inventory")?;
        let pvp = p.flag("pvp")?;
        fs::create_dir_all(self.players())?;
        let path = self.level_path();
        let new = !path.try_exists()?;
        let mut w = if new {
            info!(
                "Generating {} (seed {})",
                self.level, self.options.seed as i64
            );
            let mut w = generation::generate(self.options, &self.name);
            w.name = self.level.clone();
            w
        } else {
            info!("Loading {}", path.display());
            save::load(&path)?.0
        };
        if [w.width, w.depth, w.height]
            .iter()
            .any(|&v| v <= 0 || v > i16::MAX as i32)
        {
            return Err(invalid("Level dimensions unsupported by protocol 8"));
        }
        w.difficulty = difficulty;
        w.physics = physics;
        w.mob_griefing = mob_griefing;
        w.spawn_animals = spawn_animals;
        w.spawn_mobs = spawn_mobs;
        w.day_cycle = day_cycle;
        w.keep_inventory = keep_inventory;
        w.pvp = pvp;
        w.survival = self.options.survival;
        w.changes.clear();
        w.dirty.clear();
        w.events.clear();
        if new {
            self.save(&w)?;
        }
        Ok(w)
    }

    pub fn save(&self, world: &World) -> io::Result<()> {
        let path = self.level_path();
        if self.backups && path.try_exists()? {
            let backup = path.with_file_name(format!(
                "{} - Backup_{}.mclevel",
                self.level,
                now().as_millis()
            ));
            fs::copy(&path, backup)?;
        }
        save::save(&path, world, None)
    }
}

fn now() -> std::time::Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

pub struct AccessList {
    file: &'static str,
    entries: BTreeSet<String>,
}

impl AccessList {
    pub fn load(file: &'static str) -> io::Result<Self> {
        let data = match fs::read_to_string(file) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::File::create_new(file)?;
                String::new()
            }
            Err(e) => return Err(e),
        };
        Ok(Self {
            file,
            entries: data
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with('#'))
                .map(str::to_ascii_lowercase)
                .collect(),
        })
    }
    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains(&name.to_ascii_lowercase())
    }
    pub fn set(&mut self, name: &str, enabled: bool) -> io::Result<()> {
        let name = name.to_ascii_lowercase();
        if self.entries.contains(&name) == enabled {
            return Ok(());
        }
        if enabled {
            self.entries.insert(name.clone());
        } else {
            self.entries.remove(&name);
        }
        let tmp = Path::new(self.file).with_extension("tmp");
        let data: String = self
            .entries
            .iter()
            .flat_map(|s| [s.as_str(), "\n"])
            .collect();
        if let Err(e) = fs::write(&tmp, data).and_then(|_| fs::rename(tmp, self.file)) {
            if enabled {
                self.entries.remove(&name);
            } else {
                self.entries.insert(name);
            }
            return Err(e);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config(overrides: &str) -> io::Result<Config> {
        let mut p = Properties::default();
        p.parse(DEFAULTS)?;
        p.parse(overrides)?;
        Config::new(p)
    }
    #[test]
    fn offline_is_local_unless_explicitly_enabled() {
        assert!(config("server-ip=").unwrap().address.ip().is_loopback());
        assert!(config("server-ip=0.0.0.0").is_err());
        assert!(config("server-ip=::\npassword-required=true").is_err());
        assert!(config("server-ip=::\npassword-required=true\npassword=required").is_ok());
        assert!(config("server-ip=0.0.0.0\nallow-insecure-offline=true").is_ok());
        assert!(
            config("server-ip=0.0.0.0\nonline-mode=true")
                .unwrap()
                .online
        );
    }
    #[test]
    fn reject_unsafe_saves_and_bad_tick_intervals() {
        assert!(config("level-name=../escape").is_err());
        assert!(config("autosave-time=0").is_err());
        assert_eq!(config("level-seed=-12").unwrap().options.seed as i64, -12);
    }
}
