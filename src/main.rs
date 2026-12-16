//! `loom-relay`: set `LOOM_RELAY_TOKEN` (any 16+ characters; it keeps strangers off your server) and run it on a
//! machine your Mac and phone can both reach. `LOOM_RELAY_ADDR` changes where it listens (UDP, default 0.0.0.0:7348).

use std::io::Read;
use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    let addr: SocketAddr = match std::env::var("LOOM_RELAY_ADDR") {
        Ok(a) => a.parse().unwrap_or_else(|_| fail(&format!("LOOM_RELAY_ADDR isn't an address and port: {a}"))),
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
    println!("loom-relay listening on UDP {bound}.");
    println!("In Loom, Settings → Relay → Relay server: {token}@<this machine's address>:{port}");
    loom_relay::serve(endpoint, token).await;
}

fn fail(why: &str) -> ! {
    eprintln!("loom-relay: {why}");
    std::process::exit(2)
}
