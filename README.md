# loom-relay

Joins a [Loom](https://github.com/Patels-Labs/loom) Mac and its paired devices when they can't reach each other directly: your phone on 5G, your Mac at home behind a router. Both connect **out** to the relay, and it copies bytes between them.

- **It can't read anything.** The Mac and the device seal everything end to end with Noise before it leaves. The relay sees sealed bytes and the Mac's public key, nothing more.
- **It keeps nothing.** No accounts, no database, no disk. Restart it whenever you like; Macs reconnect by themselves.
- **It's yours.** Loom runs no public relay. Host this one on a small server, a Raspberry Pi, or a box you already have.

If your devices share a network, or you use Tailscale, you don't need this at all: they connect directly.

## Run it

```bash
cargo install --git https://github.com/Patels-Labs/loom-relay
LOOM_RELAY_TOKEN=<16+ random characters> loom-relay
```

Start it without a token and it suggests one. It listens on UDP 7348 (`LOOM_RELAY_ADDR=0.0.0.0:7348` to change it), so open that UDP port in your server's firewall. It prints what to paste into Loom:

```
In Loom, Settings → Relay → Relay server: <token>@<this machine's address>:7348
```

The token keeps strangers from using your server for their own traffic. It doesn't protect what you send; Noise does that.

## Deploy it

Any machine with a public address and **inbound UDP** works: a small VPS, a Raspberry Pi with the port forwarded, a box you already have. Hosts that only pass HTTP or TCP (Cloud Run, Heroku, most serverless) can't carry it: it speaks QUIC, which is UDP.

1. Make a token (`openssl rand -hex 16`) and put it in an env file, from [`deploy/relay.env.example`](deploy/relay.env.example). Keep that file private.
2. Open **UDP 7348** in the server's firewall (and the cloud provider's security group, if it has one).
3. Run it, one of two ways:
   - **Docker:** `docker build -t loom-relay .`, then `docker run -d --name loom-relay --restart unless-stopped -p 7348:7348/udp --log-opt max-size=10m --log-opt max-file=3 --env-file relay.env loom-relay`. (Keep `LOOM_RELAY_ADDR` at port 7348 here, or change both sides of `-p` with it.)
   - **systemd:** build it on the server (`cargo build --release`; the binary is `target/release/loom-relay`) and follow the steps at the top of [`deploy/loom-relay.service`](deploy/loom-relay.service).
4. In Loom, Settings → Relay → Relay server: `<token>@<server address or name>:7348`. The page says when it's connected.

Its log has a line per event (connections refused and why, Macs registering, devices joining), with addresses and a short key prefix. It never logs the token, or prints it at start. It stops cleanly on SIGTERM, so `docker stop` and `systemctl restart` tell everyone at once; Macs reconnect by themselves.

The token is in the pairing link and QR code (a device needs it to reach the relay), so share those as you would the token, and change the token if one gets out: set a new one, restart, and re-enter it in Loom.

## How it works

The wire is described at the top of [`src/lib.rs`](src/lib.rs). In short, over QUIC:

1. The Mac connects, proves it holds its key (Noise XN), and waits under its public key. Only that key's holder can register under it; a newer registration replaces an older one, so a Mac that changes networks is back at once.
2. A device connects and names the Mac's public key (it got it from the pairing QR code). The relay opens a stream to that Mac and joins the two.
3. The Mac and the device then run Loom's ordinary handshake inside that pipe, exactly as they would directly. If either end goes away, the other is told at once.

## License

MIT
