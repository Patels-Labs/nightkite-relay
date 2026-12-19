// SPDX-License-Identifier: MIT
//! `nightkite-relay`: set `NIGHTKITE_RELAY_TOKEN` (any 16+ characters; it keeps strangers off your server) and run it on a
//! machine your Mac and phone can both reach. `NIGHTKITE_RELAY_ADDR` changes where it listens (UDP, default 0.0.0.0:7348; an address or a name, with a port).

use std::io::Read;
use std::net::{SocketAddr, ToSocketAddrs};

#[tokio::main]
async fn main() {
    let addr: SocketAddr = match setting("ADDR") {
        // An address and port, or a name and port (Fly's `fly-global-services:7348`).
        Some(a) => a.to_socket_addrs().ok().and_then(|mut all| all.next()).unwrap_or_else(|| fail(&format!("NIGHTKITE_RELAY_ADDR isn't an address and port: {a}"))),
        None => SocketAddr::from(([0, 0, 0, 0], nightkite_relay::DEFAULT_PORT)),
    };
    let token = setting("TOKEN").unwrap_or_default();
    if let Err(e) = nightkite_relay::check_token(&token) {
        let mut bytes = [0u8; 16];
        if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_err() {
            fail(&e);
        }
        let fresh: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        fail(&format!("{e}. For example: NIGHTKITE_RELAY_TOKEN={fresh} nightkite-relay"));
    }
    let endpoint = nightkite_relay::server_config()
        .and_then(|c| quinn::Endpoint::server(c, addr))
        .unwrap_or_else(|e| fail(&format!("can't listen on {addr}: {e}")));
    let bound = endpoint.local_addr().unwrap_or(addr);
    let port = bound.port();
    // The token isn't printed: logs are kept by whatever runs this, and the token is the only key to the server.
    println!("nightkite-relay listening on UDP {bound}.");
    println!("In Nightkite, Settings → Relay → Relay server: <your token>@<this machine's address>:{port}");
    tokio::select! {
        () = nightkite_relay::serve(endpoint.clone(), token) => {}
        () = stop() => {
            // Tell everyone at once (Macs reconnect by themselves), rather than leaving them to time out.
            println!("nightkite-relay: stopping.");
            endpoint.close(0u32.into(), b"restarting");
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), endpoint.wait_idle()).await;
        }
    }
}

/// `NIGHTKITE_RELAY_<name>`, or `LOOM_RELAY_<name>` from before the rename, so a server set up then needs no change.
/// One left empty, as in the example file, counts as not set.
fn setting(name: &str) -> Option<String> {
    ["NIGHTKITE", "LOOM"].iter().find_map(|p| std::env::var(format!("{p}_RELAY_{name}")).ok().filter(|v| !v.is_empty()))
}

/// Ctrl-C, or SIGTERM (what `docker stop` and systemd send).
async fn stop() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("can watch for SIGTERM");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

fn fail(why: &str) -> ! {
    eprintln!("nightkite-relay: {why}");
    std::process::exit(2)
}
