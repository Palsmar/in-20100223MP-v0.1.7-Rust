# Hosting an Indev MP server for browser players

**Indev WebSocket 1.2.0** lets the [browser game](https://palsmar.github.io/in-20100223MP-v0.1.7-Rust/) and desktop players join the same Java server. The mod handles secure WebSockets (WSS) itself and reloads renewed certificates without disconnecting players.

This guide uses `play.example.com` as **your server's hostname**. Replace it with your hostname or public IP address. Keep `https://palsmar.github.io` unchanged if players use the linked game.

## 1. Check your server and network

- Use **Indev Server Mod Loader 1.0.0** (`server-modloader-1.0.0.jar`, Indev server v1.3.6, protocol 8). This is not a plugin for modern Minecraft, Paper or Spigot.
- Use a current Java runtime. Java 25 was tested with OpenSSL 3. Older Java 8 releases may not read modern PKCS#12 files.
- If using a hostname, point its DNS **A** record at the server's public IPv4 address. Only add an **AAAA** record if IPv6 also reaches the server. Skip DNS if using a public IP certificate.
- Allow inbound **TCP 25566** in the host firewall and forward it to the server if you're behind a router. On a hosting panel, request a second TCP port. If it's different, change both `websocket-port` and the address you give players.
- Keep the existing desktop TCP port (normally `25565`) separate. You only need to expose it for desktop players. Voice chat uses the game connection.

> **Before opening the server to players:** The browser cannot verify Minecraft sessions, so it requires `online-mode=false` for the whole server. Anyone who can join can claim another player's name, including an operator's. WSS encrypts the connection; it does not verify player identities. Use a separate server if you need verified desktop accounts. For a private group, restrict network access, remove name-based operator privileges and use the server console for administration.

## 2. Install the mod

Stop the server and back up the entire server folder, including `saves/`. Use the modloader JAR **instead of** the original server JAR. Put `indev-websocket.jar` in `mods/` next to it, replacing any older copy. No client mod is needed.

If you have the source project rather than a built mod, put the loader in `originals/` and run `./java-websocket-mod/build.sh` from the project root using Bash and a current JDK. Copy `target/indev-websocket.jar` to the server's `mods/` directory.

## 3. Get a certificate for your hostname or public IP

The HTTPS game requires `wss://` and a certificate trusted by the player's browser. The certificate must cover the exact hostname or IP players enter. If you already have `fullchain.pem` and `privkey.pem`, skip issuance. No OpenSSL conversion is needed.

For a new certificate, install [Certbot](https://certbot.eff.org/) and choose **one** of the commands below. Standalone validation needs inbound TCP port 80 free and reachable for issuance and renewal. Port 80 isn't used for gameplay.

**Hostname:**

```bash
sudo certbot certonly --standalone --cert-name indev -d play.example.com
```

**Public IP without a domain:** use [Certbot 5.4 or newer](https://letsencrypt.org/2026/03/11/shorter-certs-certbot/). Replace `203.0.113.10` with your own public IP. This example uses a virtual environment on Oracle Linux; use the same Certbot executable for renewal.

```bash
sudo /opt/certbot/bin/certbot certonly --standalone --cert-name indev \
  --preferred-profile shortlived --ip-address 203.0.113.10
```

Certbot prints the actual certificate and key paths. Use the `live/indev/` paths, **not** versioned files under `archive/`. The mod follows symlinks on each check. Java needs read access to both files and search permission on their parent directories. If it doesn't have access, use the [restricted copy hook](#restricted-copy-hook) below. Don't run the server as root or make the private key world-readable.

## 4. Configure `server.properties`

Your server folder should now look like this:

```text
server/
  server-modloader-1.0.0.jar
  server.properties
  mods/
    indev-websocket.jar
```

With the server stopped, edit the existing settings or add them if missing. Don't duplicate keys. If this is a fresh server, create `server.properties` as a plain text file.

```properties
online-mode=false
websocket-port=25566
websocket-keystore=
websocket-cert-file=/etc/letsencrypt/live/indev/fullchain.pem
websocket-key-file=/etc/letsencrypt/live/indev/privkey.pem
websocket-reload-seconds=60
websocket-origins=https://palsmar.github.io
voicechat-enabled=true
```

- `websocket-origins` is the **website hosting the game**, not your game server. Use the exact scheme and host, with a non-default port if applicable. No repository path or trailing slash. Separate multiple allowed origins with commas. This list isn't a substitute for login authentication.
- PEM mode requires both files. Use the server certificate first, followed by its intermediates, and one matching **unencrypted** RSA or EC key (`PRIVATE KEY`, `RSA PRIVATE KEY` or `EC PRIVATE KEY`). Paths may be absolute or relative to the server's working directory. On Windows use forward slashes, e.g. `C:/Indev/tls/privkey.pem`.
- **Already using PKCS#12?** Keep `websocket-keystore=server.p12` and leave both PEM settings empty. Existing setups get automatic reloading too. To switch to PEM, clear `websocket-keystore` and set both file paths. Restart once after changing settings.
- Either certificate source makes the port **WSS only**. Setting both sources, only half a PEM pair or invalid credentials stops the browser listener at startup, not desktop TCP. Leaving all three file settings empty selects unencrypted WS, which the HTTPS game rejects. `websocket-port=0` disables the browser listener.
- Both listeners use `server-ip`. If it's `127.0.0.1`, only local connections work. A blank value listens on all interfaces; keep any binding required by your hosting provider.
- Voice chat is optional. Set `voicechat-enabled=false` to turn it off.

## 5. Start the server

Run Java **from the server folder**. For PEM, no password or environment variable is required:

```sh
java -Xmx1G -jar server-modloader-1.0.0.jar nogui
```

Look for **`Secure WebSocket (WSS) listening on`** followed by the expected address and port. The normal Minecraft startup message alone doesn't confirm WSS is running.

### PKCS#12 only

Use the following instructions instead of the PEM command if using a `.p12` or `.pfx` file. The store and private key must use the same nonempty password. Supply it through `INDEV_WEBSOCKET_KEYSTORE_PASSWORD`, not `server.properties`. Players never enter it.

**Hosting panel or service:** Set that environment variable as a protected secret for the Java process. Select `server-modloader-1.0.0.jar` as the startup JAR and restart. For an interactive start, use one of the following commands.

**Linux or macOS (Bash)**

```bash
(
  IFS= read -rsp 'Keystore password: ' INDEV_WEBSOCKET_KEYSTORE_PASSWORD
  printf '\n'
  export INDEV_WEBSOCKET_KEYSTORE_PASSWORD
  exec java -Xmx1G -jar server-modloader-1.0.0.jar nogui
)
```

**Windows (PowerShell 7.1 or later)**

```powershell
$env:INDEV_WEBSOCKET_KEYSTORE_PASSWORD = Read-Host 'Keystore password' -MaskInput
try {
    java -Xmx1G -jar .\server-modloader-1.0.0.jar nogui
} finally {
    Remove-Item Env:\INDEV_WEBSOCKET_KEYSTORE_PASSWORD
}
```

## 6. Invite players and test

Ask someone outside your home network to open the [browser game](https://palsmar.github.io/in-20100223MP-v0.1.7-Rust/), select **Multiplayer → Direct connect**, enter a username and use this address:

```text
wss://play.example.com:25566
```

For an IP certificate, use the address on the certificate, e.g. `wss://203.0.113.10:25566`. Include `wss://` and the port. A bare hostname defaults to port `25565`. After the world loads, test chat. For voice, open **Esc → Options → Voice Chat**, enable the microphone and allow the browser permission prompt.

## 7. Automate renewal

**Certbot renews; the mod reloads.** Keep a Certbot timer or cron job running even when nobody is playing. IP certificates last just over six days. Check for an existing timer before adding a job. For a virtual environment without a timer, an example entry in root's crontab (`sudo crontab -e`) is:

```cron
17 3,15 * * * /opt/certbot/bin/certbot renew --quiet
```

Test validation with `sudo /opt/certbot/bin/certbot renew --cert-name indev --dry-run`. A dry run doesn't replace the live certificate. With direct PEM access, no deploy hook is needed.

The mod checks file contents every `websocket-reload-seconds` (default 60, minimum 1). Look for `Reloaded WebSocket TLS certificate for new connections`. Existing connections stay open. If a file is missing, expired, malformed or doesn't match its partner, the mod keeps the last working certificate and retries. Fix the problem before that certificate expires. For PKCS#12 replace the keystore at the same path with the same password.

### Restricted copy hook

Use this **only if Java cannot read Certbot's live files**. Instead of granting Java access to all certificates, copy only this pair on renewal. Save the following as `/etc/letsencrypt/renewal-hooks/deploy/indev` with root ownership. Replace `indev` in `group=indev` with a private group that the game service account belongs to. Adjust the lineage check if Certbot printed a different path.

```sh
#!/bin/sh
set -eu
[ "$RENEWED_LINEAGE" = /etc/letsencrypt/live/indev ] || exit 0
group=indev
dest=/etc/indev/tls
install -d -o root -g "$group" -m 0750 "$dest"
for file in fullchain.pem privkey.pem; do
    install -o root -g "$group" -m 0640 "$RENEWED_LINEAGE/$file" "$dest/$file.new"
    mv -f "$dest/$file.new" "$dest/$file"
done
```

Enable it and make the first copy:

```bash
sudo chmod 0700 /etc/letsencrypt/renewal-hooks/deploy/indev
sudo env RENEWED_LINEAGE=/etc/letsencrypt/live/indev /etc/letsencrypt/renewal-hooks/deploy/indev
```

Change the two PEM settings to `/etc/indev/tls/fullchain.pem` and `/etc/indev/tls/privkey.pem` before starting Java. Certbot runs the hook after successful renewals. Never distribute private keys or keystores.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No WebSocket startup message | Confirm the loader found `indev-websocket 1.2.0`, the JAR is in `mods/`, and `websocket-port` isn't `0`. |
| `Cannot start Secure WebSocket (WSS) listener` | Check the next console line. Verify paths, file permissions, key and certificate pairing, dates and available port. Use either PEM or PKCS#12, not both. |
| `WebSocket TLS reload failed` | The old certificate is still active. Check both new files as the Java service account and correct the error. The mod retries without a restart. |
| `parseAlgParameters failed` on Java 8 | Update the Java runtime used by the server, not just the one in your terminal. Java 8u291 could not open an OpenSSL 3 export in testing. |
| Browser reports `WebSocket failed` | Check the exact URL, DNS, firewall and port forwarding. In the browser's Network → WS panel, `403` means the website origin isn't allowed. A certificate error means the hostname, trust chain or dates need checking. |
| Server requires a verified Minecraft session | Check `online-mode=false` on the intended server and restart it. |
| Players can join but can't speak | Check `voicechat-enabled`, the in-game microphone toggle and the browser's site permissions. Hiding the game tab turns the microphone off. |

