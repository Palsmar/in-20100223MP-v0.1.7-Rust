//! Standalone protocol-8 server. Socket workers own byte streams; all game and
//! access-list mutations happen on one 20 Hz simulation thread.
macro_rules! info {
    ($($arg:tt)*) => { crate::log(format_args!($($arg)*),false) }
}
macro_rules! warn_log {
    ($($arg:tt)*) => { crate::log(format_args!($($arg)*),true) }
}

#[path = "server/admission.rs"]
mod admission;
use admission::Pending;
#[path = "server/commands.rs"]
mod commands;
#[path = "server/config.rs"]
mod config;
#[cfg(feature = "client")]
#[path = "server/gui.rs"]
mod gui;
#[path = "server/play.rs"]
mod play;
#[path = "server/sync.rs"]
mod sync;
#[path = "server/transport.rs"]
mod transport;

use config::{AccessList, Config};
use glam::Vec3;
use indev::{protocol, save, Action, Packet, Player, World};
use std::{
    collections::HashMap,
    io::{self, BufRead},
    net::TcpListener,
    path::PathBuf,
    sync::{mpsc, Arc, Weak},
    thread,
    time::{Duration, Instant},
};
use sync::{Tracked, View};
use transport::{Link, Snapshot};

const STEP: Duration = Duration::from_millis(50);

fn log(args: std::fmt::Arguments<'_>, error: bool) {
    use std::{
        fs::OpenOptions,
        io::Write,
        sync::{LazyLock, Mutex},
        time::{SystemTime, UNIX_EPOCH},
    };
    static LOG: LazyLock<Mutex<Option<std::fs::File>>> = LazyLock::new(|| {
        Mutex::new(
            OpenOptions::new()
                .create(true)
                .append(true)
                .open("server.log")
                .ok(),
        )
    });
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let line = format!(
        "{:02}:{:02}:{:02}  {args}",
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60
    );
    if error {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
    if let Some(file) = LOG.lock().unwrap().as_mut() {
        let _ = writeln!(file, "{line}");
    }
    #[cfg(feature = "client")]
    gui::message(&line);
}

struct Client {
    link: Link,
    player: Player,
    path: PathBuf,
    view: View,
    op: bool,
    solid: bool,
    invincible: bool,
    window_id: u8,
    transaction: Option<(u8, i16)>,
    chatter: u32,
    drops: u16,
    audio: usize,
    move_budget: f32,
    last_action: u64,
    last_attack: u64,
    last_swing: u64,
}

impl Client {
    fn save(&self) -> io::Result<()> {
        save::save_player(&self.path, &self.player)
    }
    fn kick(&mut self, reason: &str) {
        info!(
            "Disconnecting {} ({}): {reason}",
            self.player.name, self.link.ip
        );
        self.link.close(reason);
    }
    fn message(&mut self, text: impl Into<String>) {
        self.link.send(&Packet::Chat(text.into()));
    }
    fn teleport(&mut self, pos: Vec3, yaw: f32, pitch: f32) {
        let p = &mut self.player;
        p.pos = pos;
        p.prev_pos = pos;
        p.vel = Vec3::ZERO;
        p.yaw = yaw;
        p.pitch = pitch;
        p.fall_distance = 0.;
        p.on_ground = false;
        self.link.send(&sync::position(p));
    }
}

struct Server {
    config: Config,
    world: World,
    clients: Vec<Client>,
    pending: Vec<Pending>,
    transfers: Vec<Weak<Snapshot>>,
    tracked: HashMap<i32, Tracked>,
    ops: AccessList,
    bans: AccessList,
    ip_bans: AccessList,
    muted: AccessList,
    silenced: bool,
    stopping: bool,
    ticks: u64,
    next_id: i32,
}

fn broadcast(clients: &mut [Client], except: Option<i32>, packet: Packet) {
    for c in clients {
        if Some(c.player.id) != except {
            c.link.send(&packet);
        }
    }
}

fn valid_name(name: &str) -> bool {
    (2..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Server {
    fn new(config: Config) -> io::Result<Self> {
        Ok(Self {
            ops: AccessList::load("ops.txt")?,
            bans: AccessList::load("banned-players.txt")?,
            ip_bans: AccessList::load("banned-ips.txt")?,
            muted: AccessList::load("muted-players.txt")?,
            world: config.load()?,
            config,
            clients: Vec::new(),
            pending: Vec::new(),
            transfers: Vec::new(),
            tracked: HashMap::new(),
            silenced: false,
            stopping: false,
            ticks: 0,
            next_id: 1,
        })
    }
    fn chat(&mut self, text: String) {
        info!("{text}");
        broadcast(&mut self.clients, None, Packet::Chat(text));
    }
    fn save(&self) -> io::Result<()> {
        let mut result = self.config.save(&self.world);
        for c in &self.clients {
            if let Err(e) = c.save() {
                warn_log!("Error saving {}: {e}", c.player.name);
                if result.is_ok() {
                    result = Err(e);
                }
            }
        }
        result
    }
    fn retire(&mut self) {
        for i in (0..self.clients.len()).rev() {
            if !self.clients[i].link.closed {
                continue;
            }
            let mut c = self.clients.swap_remove(i);
            self.world.act(&mut c.player, Action::Close);
            if let Err(e) = c.save() {
                warn_log!("Error saving {}: {e}", c.player.name);
            }
            broadcast(&mut self.clients, None, Packet::Destroy(c.player.id));
            self.chat(format!("&e{} left the game", c.player.name));
        }
    }
    fn shutdown(&mut self) -> io::Result<()> {
        info!("Stopping server; saving {}", self.config.level);
        for c in &mut self.clients {
            self.world.act(&mut c.player, Action::Close);
            c.link.close("Server closed!");
        }
        let result = self.save();
        let writers: Vec<_> = self
            .pending
            .drain(..)
            .map(|p| p.link)
            .chain(self.clients.drain(..).map(|c| c.link))
            .map(Link::finish)
            .collect();
        for writer in writers {
            let _ = writer.join();
        }
        result
    }
    fn accept(&mut self, listener: &TcpListener) {
        for _ in 0..16 {
            let (socket, addr) = match listener.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    warn_log!("Accept error: {e}");
                    break;
                }
            };
            if self.pending.len() >= 32
                || self
                    .pending
                    .iter()
                    .filter(|p| p.link.ip == addr.ip())
                    .count()
                    >= self.config.max_connections
            {
                continue;
            }
            match Link::accept(socket, Arc::clone(&self.config.websocket_origins)) {
                Ok(link) => self.pending.push(Pending::new(link)),
                Err(e) => warn_log!("Unable to accept {addr}: {e}"),
            }
        }
    }

    fn authorize(&self, link: &Link, name: &str) -> Result<bool, &'static str> {
        if self.ip_bans.contains(&link.ip.to_string()) {
            return Err("Your IP address is banned from this server!");
        }
        if self.bans.contains(name) {
            return Err("You are banned from this server!");
        }
        if self
            .clients
            .iter()
            .any(|c| c.player.name.eq_ignore_ascii_case(name))
        {
            return Err("You're already logged in!");
        }
        if self.clients.iter().filter(|c| c.link.ip == link.ip).count()
            >= self.config.max_connections
        {
            return Err("Too many connections!");
        }
        let op = (link.is_local() || self.config.remote_ops) && self.ops.contains(name);
        let reserve = usize::from(!op && self.config.admin_slot);
        if self.clients.len() + reserve >= self.config.max_players {
            return Err("The server is full!");
        }
        Ok(op)
    }

    fn load_player(&self, name: &str) -> io::Result<(Player, PathBuf)> {
        let path = self.config.player_path(name)?;
        let mut p = Player::new(name, &self.world);
        if path.try_exists()? {
            save::load_player(&path, &mut p)?;
        }
        p.name = name.into();
        p.survival = self.world.survival;
        p.remote = true;
        p.id = self.next_id;
        p.hurt_time = 60;
        if !p.pos.is_finite()
            || p.pos.abs().max_element() > 65536.
            || !self.world.clear(p.pos, 0.6, 1.8)
        {
            p.pos = self.world.spawn_position();
            p.vel = Vec3::ZERO;
        }
        p.inv.selected = 0;
        p.prev_pos = p.pos;
        Ok((p, path))
    }

    fn login(&mut self, mut link: Link, name: String, snapshot: &mut Option<Arc<Snapshot>>) {
        let op = match self.authorize(&link, &name) {
            Ok(op) => op,
            Err(msg) => {
                link.close(msg);
                return;
            }
        };
        let (player, path) = match self.load_player(&name) {
            Ok(pair) => pair,
            Err(e) => {
                warn_log!("Failed to load {name}: {e}");
                link.close("Unable to load player data.");
                return;
            }
        };
        if snapshot.is_none() {
            // Bound the number of large level copies held by slow readers.
            if self.transfers.len() >= 2 {
                link.close("Level transfer busy; please reconnect.");
                return;
            }
            let snap = Arc::new(Snapshot::new(&self.world));
            self.transfers.push(Arc::downgrade(&snap));
            *snapshot = Some(snap);
        }
        info!("{} logged in as {name}", link.ip);
        self.next_id = self.next_id % 999_999 + 1;
        while self.clients.iter().any(|c| c.player.id == self.next_id) {
            self.next_id = self.next_id % 999_999 + 1;
        }
        link.send(&Packet::Login(
            protocol::VERSION,
            self.config.name.clone(),
            self.config.motd.clone(),
            if op { 100 } else { 0 },
        ));
        link.level(Arc::clone(snapshot.as_ref().unwrap()));
        let view = View::new(&player);
        let mut client = Client {
            link,
            player,
            path,
            view,
            op,
            solid: false,
            invincible: false,
            window_id: 0,
            transaction: None,
            chatter: 0,
            drops: 0,
            audio: 0,
            move_budget: 3.,
            last_action: 0,
            last_attack: 0,
            last_swing: 0,
        };
        client.initial_state(&self.world);
        for other in &mut self.clients {
            sync::spawn_player(&mut client.link, &other.player);
            sync::spawn_player(&mut other.link, &client.player);
        }
        client.message(format!("&eWelcome to {}!", self.config.name));
        client.message(format!("&e{}", self.config.motd));
        self.clients.push(client);
        self.send_entities(self.clients.len() - 1);
        self.chat(format!("&e{name} joined the game"));
    }

    fn process_logins(&mut self) {
        self.transfers.retain(|w| w.strong_count() != 0);
        let mut snapshot = None;
        for i in (0..self.pending.len()).rev() {
            let pending = &mut self.pending[i];
            match pending.poll(&self.config) {
                Ok(Some(name)) => {
                    let link = self.pending.swap_remove(i).link;
                    self.login(link, name, &mut snapshot);
                }
                Ok(None) if !pending.link.closed => pending.link.flush(),
                other => {
                    if let Err(reason) = other {
                        pending.link.close(reason);
                    }
                    self.pending.swap_remove(i);
                }
            }
        }
    }

    fn tick(&mut self, listener: &TcpListener) {
        self.ticks += 1;
        self.accept(listener);
        self.process_logins();
        for i in 0..self.clients.len() {
            self.clients[i].begin_tick();
            for _ in 0..64 {
                let Some(packet) = self.clients[i].link.packet() else {
                    break;
                };
                self.handle(i, packet);
                if self.stopping {
                    return;
                }
            }
        }
        self.retire();
        let mut players: Vec<_> = self.clients.iter_mut().map(|c| &mut c.player).collect();
        self.world.tick(&mut players);
        self.replicate();
        for c in &mut self.clients {
            c.link.flush();
        }
        if self.config.autosave.is_some_and(|n| self.ticks % n == 0) {
            if let Err(e) = self.save() {
                warn_log!("Autosave failed: {e}");
            }
        }
    }
}

fn run() -> io::Result<()> {
    let Some((config, _gui)) = Config::from_args()? else {
        return Ok(());
    };
    let (tx, rx) = mpsc::sync_channel(64);
    #[cfg(feature = "client")]
    let commands = tx.clone();
    thread::Builder::new()
        .name("console".into())
        .spawn(move || {
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        })?;
    #[cfg(feature = "client")]
    if _gui {
        return gui::launch(config, commands, rx);
    }
    serve(config, rx)
}

fn serve(config: Config, rx: mpsc::Receiver<String>) -> io::Result<()> {
    let listener = TcpListener::bind(config.address)?;
    listener.set_nonblocking(true)?;
    let mut server = Server::new(config)?;
    info!(
        "Indev protocol {} listening on {}. Type help for commands.",
        protocol::VERSION,
        listener.local_addr()?
    );
    let mut next = Instant::now();
    while !server.stopping {
        for command in rx.try_iter().take(64) {
            server.command(None, &command);
            if server.stopping {
                break;
            }
        }
        if server.stopping {
            break;
        }
        server.tick(&listener);
        #[cfg(feature = "client")]
        if server.ticks % 10 == 0 {
            gui::sample(&server);
        }
        next += STEP;
        let now = Instant::now();
        if now > next + STEP * 5 {
            next = now;
        }
        thread::sleep(next.saturating_duration_since(now));
    }
    drop(listener);
    server.shutdown()
}

fn main() {
    if let Err(e) = run() {
        eprintln!("Server error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn usernames_cannot_escape_player_save_directory() {
        for name in [
            ".",
            "..",
            "Alice ",
            " x",
            "a/b",
            "a\\b",
            "a\0b",
            "abc\n",
            "12345678901234567",
        ] {
            assert!(!valid_name(name));
        }
        assert!(valid_name("Player_123"));
    }
}
