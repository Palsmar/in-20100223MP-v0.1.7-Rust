use super::{invalid, now, Client, Connection, Instant};
use crate::protocol::{inflate, VERSION};
use crate::{Inventory, Packet, Player, Window, World};
use glam::Vec3;
#[cfg(not(target_arch = "wasm32"))]
use std::future::Future;
use std::io;
use std::time::Duration;

// Larger than the largest normal generated maps. Both independent gzip
// streams and the expanded volume must be bounded before allocating a World.
const MAX_CELLS: usize = 64 * 1024 * 1024;
const MAX_COMPRESSED: usize = MAX_CELLS + 1024 * 1024;
const LEVEL_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Default)]
struct Transfer {
    blocks: Vec<u8>,
    data: Vec<u8>,
}

impl Transfer {
    fn append(buffer: &mut Vec<u8>, bytes: &[u8]) -> io::Result<()> {
        if buffer.len() + bytes.len() > MAX_COMPRESSED {
            return Err(invalid("Compressed level too large"));
        }
        buffer.extend_from_slice(bytes);
        Ok(())
    }

    fn finish(self, width: i16, depth: i16, height: i16, time: i32, sky: i32) -> io::Result<World> {
        if !(1..=4096).contains(&width)
            || !(1..=4096).contains(&depth)
            || !(1..=256).contains(&height)
            || width as usize * depth as usize > MAX_CELLS / height as usize
        {
            return Err(invalid("Invalid network level dimensions"));
        }
        let mut world = World::new(width.into(), height.into(), depth.into());
        inflate(&self.blocks, &mut world.blocks).map_err(|e| invalid_stream("blocks", e))?;
        drop(self.blocks);
        inflate(&self.data, &mut world.data).map_err(|e| invalid_stream("metadata", e))?;
        world.time = time.rem_euclid(24000);
        world.sky_brightness = sky;
        // Only the server runs block ticks. Incoming changes still relight the mesh.
        world.physics = false;
        Ok(world)
    }
}

fn invalid_stream(name: &str, e: io::Error) -> io::Error {
    let message = if e.kind() == io::ErrorKind::UnexpectedEof {
        format!("Truncated level {name}")
    } else {
        format!("Invalid level {name}: {e}")
    };
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// Native I/O blocks on a loading worker; browser I/O yields to the frame loop.
async fn loading_packet(
    conn: &mut Connection,
    messages: &mut Vec<String>,
    deadline: Instant,
) -> io::Result<Packet> {
    loop {
        #[cfg(not(target_arch = "wasm32"))]
        let received = conn.wait(deadline)?;
        #[cfg(target_arch = "wasm32")]
        let received = conn.wait(deadline).await?;
        match received {
            Packet::KeepAlive => conn.send(Packet::KeepAlive),
            Packet::Chat(msg) => {
                if messages.len() < 256 {
                    messages.push(msg);
                }
            }
            packet => return Ok(packet),
        }
    }
}

// The native transport waits synchronously, so the shared login future never
// yields on its worker. No async runtime or polling loop is needed there.
#[cfg(not(target_arch = "wasm32"))]
fn blocking<T>(job: impl Future<Output = T>) -> T {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(job).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => unreachable!("native transport yielded"),
    }
}

impl Client {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn connect(address: &str, name: &str, password: &str) -> io::Result<(Self, World, Player)> {
        blocking(Self::login(address, name, password))
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn connect(
        address: &str,
        name: &str,
        password: &str,
    ) -> io::Result<(Self, World, Player)> {
        Self::login(address, name, password).await
    }

    async fn login(address: &str, name: &str, password: &str) -> io::Result<(Self, World, Player)> {
        #[cfg(not(target_arch = "wasm32"))]
        let mut conn = Connection::open(address)?;
        #[cfg(target_arch = "wasm32")]
        let mut conn = Connection::open(address).await?;
        let deadline = now() + LEVEL_TIMEOUT;
        conn.send(Packet::Handshake(name.into()));
        let mut sent_login = false;
        let mut login = None;
        let mut messages = Vec::new();
        loop {
            match loading_packet(&mut conn, &mut messages, deadline).await? {
                Packet::Handshake(secret) if !sent_login => {
                    if secret != "-" {
                        #[cfg(not(target_arch = "wasm32"))]
                        crate::session::join(&secret)?;
                        #[cfg(target_arch = "wasm32")]
                        return Err(io::Error::new(io::ErrorKind::PermissionDenied,
                            "This server requires a verified Minecraft session. Use the desktop client for online-mode servers."));
                    }
                    conn.send(Packet::Login(VERSION, name.into(), password.into(), 66));
                    sent_login = true;
                }
                Packet::Login(version, title, motd, status) if sent_login && login.is_none() => {
                    if version != VERSION {
                        return Err(invalid("Server does not use Indev protocol 8"));
                    }
                    login = Some((title, motd, status));
                }
                Packet::UserType(status) if login.is_some() => login.as_mut().unwrap().2 = status,
                Packet::LevelInit if login.is_some() => break,
                _ => return Err(invalid("Unexpected packet during login")),
            }
        }
        let (server_name, motd, user_type) = login.unwrap();
        let mut client = Client {
            conn,
            server_name,
            motd,
            user_type,
            messages,
            voices: Vec::new(),
            can_respawn: true,
            ticks: 0,
            last_pos: Vec3::ZERO,
            last_angles: (0.0, 0.0),
            last_packet: now(),
            selected: 0,
            digging: None,
            placements: Default::default(),
            hit_delay: 0,
            got_health: false,
            inventory: Window::inventory(),
            transaction: 0,
            pending: Default::default(),
            entities: Default::default(),
        };
        let world = client.receive_level(deadline).await?;
        let mut player = Player::new(name, &world);
        player.inv = Inventory::default();
        client.enter_level(world, player, deadline).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn change_level(self, player: Player) -> io::Result<(Self, World, Player)> {
        blocking(self.transfer(player))
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn change_level(self, player: Player) -> io::Result<(Self, World, Player)> {
        self.transfer(player).await
    }

    // A LevelInit during play continues without repeating the handshake.
    async fn transfer(mut self, mut player: Player) -> io::Result<(Self, World, Player)> {
        let deadline = self.last_packet + LEVEL_TIMEOUT;
        self.leave_level(&mut player);
        let world = self.receive_level(deadline).await?;
        self.enter_level(world, player, deadline).await
    }

    fn leave_level(&mut self, player: &mut Player) {
        self.entities.clear();
        self.voices.clear();
        self.reset_actions(player);
        player.on_ground = false;
        player.fall_distance = 0.0;
        player.walk = 0.0;
        player.wet = false;
    }

    async fn receive_level(&mut self, deadline: Instant) -> io::Result<World> {
        let mut transfer = Transfer::default();
        loop {
            match loading_packet(&mut self.conn, &mut self.messages, deadline).await? {
                Packet::UserType(status) => self.user_type = status,
                // A new init supersedes both gzip streams, never concatenate
                // chunks from the login world and a restored dimension.
                Packet::LevelInit => transfer = Transfer::default(),
                Packet::Blocks(chunk, _) => Transfer::append(&mut transfer.blocks, &chunk)?,
                Packet::Data(chunk, _) => Transfer::append(&mut transfer.data, &chunk)?,
                Packet::Finalize(width, depth, height, _, time, sky) => {
                    return transfer.finish(width, depth, height, time, sky);
                }
                _ => return Err(invalid("Unexpected packet during level transfer")),
            }
        }
    }

    async fn enter_level(
        mut self,
        mut world: World,
        mut player: Player,
        deadline: Instant,
    ) -> io::Result<(Self, World, Player)> {
        loop {
            let packet = loading_packet(&mut self.conn, &mut self.messages, deadline).await?;
            if matches!(packet, Packet::LevelInit) {
                // A restore may also supersede a finalized lobby before
                // teleport. Keep the original deadline and the live login.
                self.leave_level(&mut player);
                drop(world);
                world = self.receive_level(deadline).await?;
                continue;
            }
            let positioned = matches!(packet, Packet::Move(..) | Packet::Position(..));
            self.handle(packet, &mut world, &mut player)?;
            if positioned {
                break;
            }
        }
        world.relight();
        self.last_packet = now();
        Ok((self, world, player))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::compress;
    use crate::{network::Poll, Action, Stack};
    use glam::IVec3;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn repeated_level_transfers_on_one_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            assert_eq!(
                Packet::read(&mut socket).unwrap(),
                Packet::Handshake("Alex".into())
            );
            Packet::Handshake("-".into()).write(&mut socket).unwrap();
            assert!(matches!(
                Packet::read(&mut socket).unwrap(),
                Packet::Login(VERSION, ..)
            ));
            Packet::Login(VERSION, "Server".into(), "Welcome".into(), 100)
                .write(&mut socket)
                .unwrap();

            for n in 1..=3u8 {
                let mut blocks = [0; 8 * 8 * 8];
                blocks[0] = n;
                let spawn = IVec3::new(n.into(), 4, 3);
                let eye = spawn.as_vec3() + 0.5;
                let mut send = |packet: Packet| packet.write(&mut socket).unwrap();
                send(Packet::LevelInit);
                send(Packet::Blocks(compress(&blocks).unwrap(), 100));
                send(Packet::KeepAlive);
                send(Packet::Chat(format!("Loading {n}")));
                send(Packet::Data(compress(&[n; 512]).unwrap(), 100));
                send(Packet::Finalize(8, 8, 8, 0, n.into(), 15));
                send(Packet::Settings(
                    "Host".into(),
                    format!("World {n}"),
                    0,
                    0,
                    0,
                    0,
                    8,
                    0,
                    0,
                    9,
                ));
                send(Packet::Gamemode(u8::from(n == 2)));
                send(Packet::Spawn(spawn));
                if n == 1 {
                    let mut slots = vec![Stack::default(); 45];
                    slots[36] = Stack::new(4, 7);
                    send(Packet::Items(0, slots));
                    send(Packet::Health(13));
                } else if n == 3 {
                    send(Packet::Slot(0, 36, Stack::new(5, 2)));
                    send(Packet::Health(17));
                }
                send(Packet::Move(eye, 0.0, n as f32, 0.0, false));
                send(Packet::Velocity(-1, IVec3::X * 4000));
                send(Packet::Player(
                    n.into(),
                    "Other".into(),
                    spawn * 32,
                    0,
                    0,
                    0,
                ));
            }
            Packet::Chat("Ready".into()).write(&mut socket).unwrap();

            let mut keepalives = 0;
            let mut moves = Vec::new();
            loop {
                match Packet::read(&mut socket).unwrap() {
                    Packet::KeepAlive => keepalives += 1,
                    Packet::Move(pos, ..) => moves.push(pos.x),
                    Packet::Chat(msg) if msg == "Arrived" => break,
                    Packet::Click(..) | Packet::Dig(..) => (),
                    other => panic!("unexpected client packet: {other:?}"),
                }
            }
            assert_eq!(keepalives, 3);
            assert_eq!(moves, [1.5, 2.5, 3.5]);
        });

        let (mut client, mut world, mut player) = Client::connect(&address, "Alex", "").unwrap();
        for n in 1..=3u8 {
            assert_eq!(world.name, format!("World {n}"));
            assert_eq!((world.blocks[0], world.data[0]), (n, n));
            assert_eq!(world.time, i32::from(n));
            assert_eq!(world.spawn, IVec3::new(n.into(), 4, 3));
            assert_eq!(player.pos, world.spawn.as_vec3() + 0.5 - Vec3::Y * 1.62);
            assert_eq!(player.prev_pos, player.pos);
            assert_eq!(player.yaw, n as f32);
            assert_eq!(player.survival, n != 2);
            assert_eq!(player.health, if n == 3 { 17 } else { 13 });
            let held = if n == 3 {
                Stack::new(5, 2)
            } else {
                Stack::new(4, 7)
            };
            assert_eq!(player.held(), held);
            assert!(player.window.is_none() && player.inv.cursor.empty());
            assert!(client.digging.is_none() && client.pending.is_empty());
            assert_eq!(player.mining, 0.0);
            assert!(client.entities.is_empty() && world.entities.is_empty());
            assert_eq!(client.messages.pop(), Some(format!("Loading {n}")));

            if n == 1 {
                client.action(&mut world, &mut player, Action::Dig(IVec3::ZERO, 1, 0));
                client.action(&mut world, &mut player, Action::Inventory);
                client.action(&mut world, &mut player, Action::Click(36, false, false));
                assert!(player.held().empty() && !player.inv.cursor.empty());
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let poll = client.poll(&mut world, &mut player).unwrap();
                if poll == Poll::LevelInit || !client.messages.is_empty() {
                    assert_eq!(
                        poll,
                        if n == 3 {
                            Poll::Playing
                        } else {
                            Poll::LevelInit
                        }
                    );
                    break;
                }
                assert!(Instant::now() < deadline);
                thread::yield_now();
            }
            assert_eq!(player.vel, Vec3::X * 0.5);
            assert_eq!(world.entities.len(), 1);
            assert_eq!(world.entities[0].id, i32::from(n));
            if n != 3 {
                (client, world, player) = client.change_level(player).unwrap();
            }
        }
        assert_eq!(client.messages, ["Ready"]);
        client.chat("Arrived");
        server.join().unwrap();
    }

    #[test]
    fn relog_restores_replacement_dimension_before_first_teleport() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            for restore in [false, true] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                assert_eq!(
                    Packet::read(&mut socket).unwrap(),
                    Packet::Handshake("Sam".into())
                );
                Packet::Handshake("-".into()).write(&mut socket).unwrap();
                assert!(matches!(
                    Packet::read(&mut socket).unwrap(),
                    Packet::Login(VERSION, ..)
                ));
                let mut wire = Vec::new();
                let mut send = |p: Packet| p.write(&mut wire).unwrap();
                send(Packet::Login(VERSION, "Host".into(), "".into(), 0));
                send(Packet::LevelInit);
                if restore {
                    send(Packet::Blocks(vec![1; 42], 1));
                    send(Packet::Data(vec![2; 31], 1));
                    send(Packet::LevelInit);
                }
                for n in 1..=if restore { 2 } else { 1 } {
                    if n == 2 {
                        send(Packet::LevelInit);
                    }
                    send(Packet::Blocks(compress(&[n; 512]).unwrap(), 100));
                    send(Packet::Data(compress(&[n; 512]).unwrap(), 100));
                    send(Packet::Finalize(8, 8, 8, 0, 0, 15));
                }
                send(Packet::Move(Vec3::splat(4.), 0., 0., 0., false));
                send(Packet::Disconnect("End of test".into()));
                use std::io::Write;
                for chunk in wire.chunks(513) {
                    socket.write_all(chunk).unwrap();
                }
                assert!(matches!(
                    Packet::read(&mut socket).unwrap(),
                    Packet::Move(..)
                ));
            }
        });
        for n in 1..=2 {
            let (mut client, world, _) = Client::connect(&address, "Sam", "").unwrap();
            assert_eq!((world.blocks[0], world.data[0]), (n, n));
            let err = client
                .conn
                .wait(Instant::now() + Duration::from_secs(5))
                .unwrap_err();
            assert_eq!(err.to_string(), "End of test");
        }
        server.join().unwrap();
    }

    #[test]
    fn truncated_level_is_not_an_empty_dimension() {
        for metadata in [true, false] {
            let mut t = Transfer {
                blocks: compress(&[1; 512]).unwrap(),
                data: compress(&[2; 512]).unwrap(),
            };
            let (bytes, name) = if metadata {
                (&mut t.data, "metadata")
            } else {
                (&mut t.blocks, "blocks")
            };
            bytes.truncate(12);
            let e = t.finish(8, 8, 8, 0, 15).err().unwrap();
            assert_eq!(e.kind(), io::ErrorKind::InvalidData);
            assert!(e.to_string().contains(name));
        }
    }

    #[test]
    fn non_square_map_uses_wire_width_depth_height() {
        let mut blocks = [0; 16 * 32 * 64];
        let mut data = blocks;
        let offset = (17 * 32 + 11) * 16 + 3;
        blocks[offset] = 17;
        data[offset] = 4;
        let t = Transfer {
            blocks: compress(&blocks).unwrap(),
            data: compress(&data).unwrap(),
        };
        let world = t.finish(16, 32, 64, 5999, 15).unwrap();
        let pos = glam::IVec3::new(3, 17, 11);
        assert_eq!((world.get(pos), world.meta(pos)), (17, 4));
    }
}
