# nightkite-relay

Joins a [Nightkite](https://github.com/Patels-Labs/nightkite) Mac and its paired devices when they can't reach each other directly: your phone on 5G, your Mac at home behind a router. Both connect **out** to the relay, and it copies bytes between them.

- **It can't read anything.** The Mac and the device seal everything end to end with Noise before it leaves. The relay sees sealed bytes and the Mac's public key, nothing more.
- **It keeps nothing.** No accounts, no database, no disk. Restart it whenever you like; Macs reconnect by themselves.
- **It's yours.** Nightkite runs no public relay. Host this one on a small server, a Raspberry Pi, or a box you already have.

> [!WARNING]
> **This is alpha software, and so is the iPhone app it serves.** Run it at your own discretion: it isn't stable yet, and we can't take responsibility for problems you run into with it.
> Until the iPhone app is released, Relay is greyed out in Nightkite's own builds: [build it yourself](https://github.com/Patels-Labs/nightkite#build-it-yourself) to try it.

If your devices share a network, or you use Tailscale, you don't need this at all: they connect directly.

## Run it

```bash
cargo install --git https://github.com/Patels-Labs/nightkite-relay
NIGHTKITE_RELAY_TOKEN=<16+ random characters> nightkite-relay
```

Start it without a token and it suggests one. It listens on UDP 7348 (`NIGHTKITE_RELAY_ADDR=0.0.0.0:7348` to change it), so open that UDP port in your server's firewall. It prints what to paste into Nightkite:

```
In Nightkite, Settings → Relay → Relay server: <token>@<this machine's address>:7348
```

The token keeps strangers from using your server for their own traffic. It doesn't protect what you send; Noise does that.

The relay makes a new self-signed certificate each time it starts, and Nightkite doesn't check it. Someone who can intercept the connection between your devices and the server could learn the token and use your relay for their own traffic. They still couldn't read or change anything you send, because Noise authenticates both ends. Pinning the certificate is planned. Until then, if you think the token has leaked, change it.

## Deploy it

Any machine with a public address and **inbound UDP** works: a small VPS, a Raspberry Pi with the port forwarded, a box you already have. Hosts that only pass HTTP or TCP (Cloud Run, Heroku, most serverless) can't carry it: it speaks QUIC, which is UDP.

1. Make a token (`openssl rand -hex 16`) and put it in an env file, from [`deploy/relay.env.example`](deploy/relay.env.example). Keep that file private.
2. Open **UDP 7348** in the server's firewall (and the cloud provider's security group, if it has one).
3. Run it, one of two ways:
   - **Docker:** `docker build -t nightkite-relay .`, then `docker run -d --name nightkite-relay --restart unless-stopped -p 7348:7348/udp --log-opt max-size=10m --log-opt max-file=3 --env-file relay.env nightkite-relay`. (Keep `NIGHTKITE_RELAY_ADDR` at port 7348 here, or change both sides of `-p` with it.)
   - **systemd:** build it on the server (`cargo build --release`; the binary is `target/release/nightkite-relay`) and follow the steps at the top of [`deploy/nightkite-relay.service`](deploy/nightkite-relay.service).
4. In Nightkite, Settings → Relay → Relay server: `<token>@<server address or name>:7348`. The page says when it's connected.

Its log has a line per event (connections refused and why, Macs registering, devices joining), with addresses and a short key prefix. It never logs the token, or prints it at start. It stops cleanly on SIGTERM, so `docker stop` and `systemctl restart` tell everyone at once; Macs reconnect by themselves.

The token is in the pairing link and QR code (a device needs it to reach the relay), so share those as you would the token, and change the token if one gets out: set a new one, restart, and re-enter it in Nightkite.

### Opening the port

The relay needs **UDP 7348 inbound**. TCP doesn't matter. Common setups:

```bash
sudo ufw allow 7348/udp                                   # Ubuntu, Debian (ufw)
sudo firewall-cmd --permanent --add-port=7348/udp && sudo firewall-cmd --reload   # Fedora, RHEL (firewalld)
```

Cloud providers have a firewall of their own in front of the server, which needs the same rule: a security group (AWS), firewall rules (Google Cloud), a firewall (DigitalOcean, Hetzner, Linode). On a home server, forward UDP 7348 on your router to it, and use a dynamic-DNS name if your address changes.

On **Fly.io**, UDP needs a dedicated IPv4 address (`fly ips allocate-v4`), a `[[services]]` entry with `protocol = "udp"` and `internal_port = 7348`, and `NIGHTKITE_RELAY_ADDR=fly-global-services:7348`, since Fly delivers UDP to that address.

### Is it working?

Turn on Settings → Relay → "Allow devices to connect" with the address set. Within a few seconds:

- Nightkite's Relay page says **Connected**.
- The relay's log (`docker logs nightkite-relay` or `journalctl -u nightkite-relay`) shows `mac 1a2b3c4d registered from <your home address>`.

Then, on your phone with Wi-Fi off, open the paired Mac in Nightkite's app. The log shows `device <phone's address> joined mac 1a2b3c4d`.

| What you see | What it usually means |
| --- | --- |
| Nightkite says "Can't reach it" | UDP 7348 is blocked: by the server's firewall, the provider's firewall, or your router. Or the address or port is wrong. |
| The log shows `refused … (token)` | The token in Nightkite doesn't match `NIGHTKITE_RELAY_TOKEN`. Paste it again. Spaces count. |
| The log shows `refused … (offline)` | A device tried to reach a Mac that isn't connected: the Mac is asleep, or Relay is off on it. |
| The Mac connects, but the phone can't | The phone's network blocks UDP (some hotel, office and mobile networks do). Try another network. |
| `refused … (full …)` | 1,024 connections at once. Someone has your token: change it. |

### Updating

It keeps no state, so updating is replacing the binary and restarting: `git pull` then `docker build` and `docker run` again, or `cargo build --release`, `install` and `systemctl restart nightkite-relay`. Macs reconnect by themselves within seconds.

### Setting it up with an AI agent

If you'd rather not do this by hand, give an agent with access to your server (Claude Code, for example) this repository and the prompt below. It covers everything above.

```text
Set up nightkite-relay (https://github.com/Patels-Labs/nightkite-relay) on this server so my Nightkite app can use it.

1. Install Docker if it isn't installed. If Docker isn't an option, install Rust and use the systemd unit in deploy/
   instead.
2. Clone the repository and build it: `docker build -t nightkite-relay .`
3. Make a token with `openssl rand -hex 16`. Write it to relay.env as NIGHTKITE_RELAY_TOKEN, from
   deploy/relay.env.example, with permissions 600. Don't print it anywhere else.
4. Open UDP port 7348 inbound in the server's firewall (ufw or firewalld). Tell me whether my cloud provider also has
   a firewall or security group that needs the same rule, and how to add it.
5. Run it: `docker run -d --name nightkite-relay --restart unless-stopped -p 7348:7348/udp
   --log-opt max-size=10m --log-opt max-file=3 --env-file relay.env nightkite-relay`
6. Check that `docker logs nightkite-relay` shows "nightkite-relay listening on UDP".
7. Finally, tell me the line to paste into Nightkite's Settings → Relay → Relay server, in the form
   <token>@<this server's public address>:7348. That is the only place the token should appear.
```

After it's done, paste that line into Nightkite and check the Relay page says Connected.

## How it works

The wire is described at the top of [`src/lib.rs`](src/lib.rs). In short, over QUIC:

1. The Mac connects, proves it holds its key (Noise XN), and waits under its public key. Only that key's holder can register under it; a newer registration replaces an older one, so a Mac that changes networks is back at once.
2. A device connects and names the Mac's public key (it got it from the pairing QR code). The relay opens a stream to that Mac and joins the two.
3. The Mac and the device then run Nightkite's ordinary handshake inside that pipe, exactly as they would directly. If either end goes away, the other is told at once.

## License

MIT
