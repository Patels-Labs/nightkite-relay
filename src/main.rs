// SPDX-License-Identifier: MIT
//! `loom-relay`: set `LOOM_RELAY_TOKEN` (any 16+ characters; it keeps strangers off your server) and run it on a
//! machine your Mac and phone can both reach. `LOOM_RELAY_ADDR` changes where it listens (UDP, default 0.0.0.0:7348; an address or a name, with a port).

use std::io::Read;
use std::net::{SocketAddr, ToSocketAddrs};

#[tokio::main]
async fn main() {
    let addr: SocketAddr = match std::env::var("LOOM_RELAY_ADDR") {
        // An address and port, or a name and port (Fly's `fly-global-services:7348`).
        Ok(a) => a.to_socket_addrs().ok().and_then(|mut all| all.next()).unwrap_or_else(|| fail(&format!("LOOM_RELAY_ADDR isn't an address and port: {a}"))),
        Err(_) => SocketAddr::from(([0, 0, 0, 0], loom_relay::DEFAULT_PORT)),
    };
    let token = std::env::var("LOOM_RELAY_TOKEN").unwrap_or_default();
    if let Err(e) = loom_relay::check_token(&token) {
        let mut bytes = [0u8; 16];
        if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_err() {
            fail(&e);
        }
        let fresh: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        fail(&format!("{e}. For example: LOOM_RELAY_TOKEN={fresh} loom-relay"));
    }
    let endpoint = loom_relay::server_config()
        .and_then(|c| quinn::Endpoint::server(c, addr))
        .unwrap_or_else(|e| fail(&format!("can't listen on {addr}: {e}")));
    let bound = endpoint.local_addr().unwrap_or(addr);
    let port = bound.port();
    // The token isn't printed: logs are kept by whatever runs this, and the token is the only key to the server.
    println!("loom-relay listening on UDP {bound}.");
    println!("In Loom, Settings → Relay → Relay server: <your token>@<this machine's address>:{port}");
    tokio::select! {
        () = loom_relay::serve(endpoint.clone(), token) => {}
        () = stop() => {
            // Tell everyone at once (Macs reconnect by themselves), rather than leaving them to time out.
            println!("loom-relay: stopping.");
            endpoint.close(0u32.into(), b"restarting");
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), endpoint.wait_idle()).await;
        }
    }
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
    eprintln!("loom-relay: {why}");
    std::process::exit(2)
}
