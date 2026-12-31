# Minecraft Indev MP — Rust

A Rust port of **in-20100223MP v0.1.7** with a desktop client, a WebAssembly browser client and a standalone multiplayer server. Desktop and browser players can share a world, chat and use proximity voice chat on compatible Indev protocol 8 servers.

**[Play in your browser](https://palsmar.github.io/in-20100223MP-v0.1.7-Rust/)** · [Desktop and server downloads](https://github.com/Palsmar/in-20100223MP-v0.1.7-Rust/releases/tag/prerelease) · [Java WebSocket mod](https://github.com/Palsmar/in-20100223MP-v0.1.7-Rust/releases/tag/indev-websocket-v1.2.0)

## Start playing

Choose **Generate new level** for singleplayer. Pick Survival or Creative, choose a world type and theme, then select **Create**. In the browser, click the game to capture the mouse. Save your world before leaving. Browser saves are local to the browser profile and site, so export a `.mclevel` backup before clearing site data or changing devices.

| Action | Default controls |
| --- | --- |
| Move, jump or swim | WASD, Space |
| Look, mine or attack, use or place | Mouse movement, left click, right click |
| Pick a block, select a slot | Middle click, mouse wheel or 1–9 |
| Inventory, Creative build menu, drop item | I, B, Q |
| Multiplayer chat, pause menu | T, Esc |
| Fog, third person, isometric screenshot | F, F5, F7 |

## Multiplayer

Open **Multiplayer → Direct connect**. Ask the server owner for the address that matches your client:

- **Hosted browser game:** Enter the full secure WebSocket URL, such as `wss://play.example.com:25566`. The certificate must cover the hostname or IP address you enter.
- **Desktop:** Enter the native TCP address, such as `play.example.com:25565`.

For voice chat, the server owner must enable `voicechat-enabled=true`. Join the server, open **Esc → Options → Voice Chat**, turn on the microphone and grant permission. Switching away from the browser tab turns the microphone off.

The browser looks up player names through [PlayerDB](https://playerdb.co/) and loads skins from `textures.minecraft.net`. If a name has no Minecraft profile or the lookup fails, the default skin remains visible. Desktop-only local skin files aren't available to the browser.

> The browser client requires `online-mode=false`. This disables account verification for the whole server. WSS encrypts the connection but does not prevent username impersonation. Don't rely on usernames alone for operator privileges.

### Hosting a server

**Existing Java Indev server:** Follow the [server owner guide](java-websocket-mod/README.md) to install the WebSocket mod for Indev Server Mod Loader 1.0.0. It covers native WSS, domain and public IP certificates, automatic certificate reloading and troubleshooting. The mod is not for modern Minecraft, Paper or Spigot.

**Rust server:** With a current stable Rust toolchain, run this from the repository root. No client assets are needed.

```sh
cargo run --locked --release --no-default-features --bin server -- nogui --dir ../indev-server
```

The server creates `../indev-server/server.properties` outside the source tree and listens on `127.0.0.1:25565` by default. Type `help` for console commands or `stop` to save and exit. A desktop client can connect directly. A locally served browser build on port 8080 can connect to `ws://127.0.0.1:25565`.

The Rust server accepts TCP and plain WebSockets on the same port. To serve the hosted HTTPS client, put the WebSocket endpoint behind a TLS reverse proxy and add `https://palsmar.github.io` to `websocket-origins` in `server.properties`.

## Build the clients

Both clients require a current stable Rust toolchain and **local game assets that aren't included in this repository**. A fresh clone can build the headless server, but not the clients, without these files. Supply assets you have permission to use in the following locations:

| Path | Contents |
| --- | --- |
| `originals-src/in-20100223MP v0.1.7/` | Extracted client resources with their original directory structure |
| `original-sounds/20100212.json` | Sound asset index |
| `original-sounds/objects/` | Sound files stored by hash as referenced by the index |

### Desktop

```sh
cargo run --locked --release --bin indev
```

For launch options, append `-- --help`. For example, to start a small Creative island with a fixed seed:

```sh
cargo run --locked --release --bin indev -- --new --creative --size small --type island --seed 42
```

### Browser

Install Bash, `jq` and Python 3, then run:

```sh
rustup target add wasm32-unknown-unknown
./web/build.sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory target/web
```

Open <http://127.0.0.1:8080/>. The build script copies the WebAssembly binary, the matching Miniquad loader and the browser scripts into `target/web/`.

The `main` branch holds the source. GitHub Pages serves the compiled client from `gh-pages`; pushing source changes to `main` does not update the live game.
