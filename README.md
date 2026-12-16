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

## How it works

The wire is described at the top of [`src/lib.rs`](src/lib.rs). In short, over QUIC:

1. The Mac connects, proves it holds its key (Noise XN), and waits under its public key. Only that key's holder can register under it; a newer registration replaces an older one, so a Mac that changes networks is back at once.
2. A device connects and names the Mac's public key (it got it from the pairing QR code). The relay opens a stream to that Mac and joins the two.
3. The Mac and the device then run Loom's ordinary handshake inside that pipe, exactly as they would directly. If either end goes away, the other is told at once.

## License

MIT
