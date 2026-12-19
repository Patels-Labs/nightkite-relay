// SPDX-License-Identifier: MIT
//! nightkite-relay joins a Nightkite Mac and its paired devices when they can't reach each other directly. Both ends connect
//! out to it; it copies bytes between them. Everything it carries is sealed end to end with Noise by the Mac and the
//! device, so it can't read or change any of it. It keeps no state on disk and knows no accounts.
//!
//! # Wire
//!
//! QUIC, ALPN `loom-relay/1`. The relay's certificate is self-signed and never checked: QUIC needs TLS, and what
//! matters is sealed inside it. Every client opens one stream and writes a preface: a role byte, then the relay's
//! token (`u8 len | bytes`); a wrong token closes the connection.
//!
//! - **Mac** (`M`): proves it holds its key with Noise XN, the Mac as initiator (three messages, each
//!   `u16 len (LE) | bytes`). Its public key is the label it waits under. The relay answers `k` and keeps the stream
//!   open while the Mac is there. A newer registration under the same key replaces an older one (a Mac that changed
//!   networks, or a Nightkite update handing over), and only the key's holder can make one.
//! - **Device** (`D`): writes the 32-byte public key of the Mac it wants. If that Mac is here, the relay opens a new
//!   stream to it and answers `k`; from then on the device's stream and that one are a pipe. Otherwise it closes the
//!   connection with the reason `offline`.
//!
//! If either end of a pipe goes away, the other end's stream is reset and stopped, so it notices at once.

use std::collections::HashMap;
use std::net::IpAddr;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use quinn::{RecvStream, SendStream};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const DEFAULT_PORT: u16 = 7348;
/// On the wire: the name from before the rename, kept so either end can be updated first.
pub const ALPN: &[u8] = b"loom-relay/1";
/// How a Mac proves it holds the key it registers under. The relay learns the Mac's public key and nothing else.
pub const PROVE: &str = "Noise_XN_25519_ChaChaPoly_BLAKE2s";
/// Pipes the relay may open to one Mac at once.
pub const PIPES: u32 = 32;
const MAC: u8 = b'M';
const DEVICE: u8 = b'D';
const OK: u8 = b'k';
/// A client has this long to say who it is, and the relay this long to open a pipe.
const WAIT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 1024;
/// Connections that haven't said who they are yet, in all and from one address: strangers can't crowd out Macs
/// and devices that have.
const MAX_HELLOS: usize = 256;
const MAX_HELLOS_PER_ADDRESS: usize = 8;

/// A token is what keeps strangers from using your relay to pass their own traffic. Letters, digits and `-._~`,
/// so it goes into a pairing link as it is.
pub fn check_token(token: &str) -> Result<(), String> {
    if !(16..=255).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b)) {
        return Err("the token must be 16 to 255 letters, digits, - . _ or ~".into());
    }
    Ok(())
}

/// Where a relay is and its token, written `token@host:port` (the port defaults to 7348).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub token: String,
    pub host: String,
    pub port: u16,
}

impl FromStr for Server {
    type Err = String;
    fn from_str(s: &str) -> Result<Server, String> {
        let (token, place) = s.trim().split_once('@').ok_or("write it as token@host:port")?;
        check_token(token)?;
        let (host, port) = if let Some(rest) = place.strip_prefix('[') {
            let (h, p) = rest.split_once(']').ok_or("an IPv6 address needs its closing ]")?;
            (h, if p.is_empty() { None } else { Some(p.strip_prefix(':').ok_or("put a : before the port")?) })
        } else if place.matches(':').count() == 1 {
            let (h, p) = place.split_once(':').expect("one colon");
            (h, Some(p))
        } else {
            (place, None)
        };
        if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c)) {
            return Err("that isn't a host name or address".into());
        }
        let port = match port {
            Some(p) => p.parse().map_err(|_| "the port should be a number")?,
            None => DEFAULT_PORT,
        };
        Ok(Server { token: token.into(), host: host.into(), port })
    }
}

impl fmt::Display for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.host.contains(':') {
            true => write!(f, "{}@[{}]:{}", self.token, self.host, self.port),
            false => write!(f, "{}@{}:{}", self.token, self.host, self.port),
        }
    }
}

// The relay.

struct State {
    token: Vec<u8>,
    /// Each Mac here, by public key, with the number of its registration.
    macs: Mutex<HashMap<[u8; 32], (u64, quinn::Connection)>>,
    next: AtomicU64,
    connections: AtomicUsize,
    /// Connections still saying hello, by address.
    hellos: Mutex<HashMap<IpAddr, usize>>,
}

/// Counts a connection while it lives, even if its task panics.
struct Counted<'a>(&'a State);
impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Relaxed);
    }
}

/// Counts a connection, by address, until it has said who it is.
struct Hello<'a>(&'a State, IpAddr);
impl Hello<'_> {
    fn new(s: &State, ip: IpAddr) -> Option<Hello<'_>> {
        let mut hellos = s.hellos.lock().expect("not poisoned");
        if hellos.values().sum::<usize>() >= MAX_HELLOS || hellos.get(&ip).copied().unwrap_or(0) >= MAX_HELLOS_PER_ADDRESS {
            return None;
        }
        *hellos.entry(ip).or_default() += 1;
        Some(Hello(s, ip))
    }
}
impl Drop for Hello<'_> {
    fn drop(&mut self) {
        let mut hellos = self.0.hellos.lock().expect("not poisoned");
        if let Some(n) = hellos.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                hellos.remove(&self.1);
            }
        }
    }
}

/// Serves on `endpoint` (made with [`server_config`]) until it's closed.
pub async fn serve(endpoint: quinn::Endpoint, token: String) {
    let state = Arc::new(State {
        token: token.into_bytes(),
        macs: Mutex::default(),
        next: AtomicU64::new(0),
        connections: AtomicUsize::new(0),
        hellos: Mutex::default(),
    });
    while let Some(incoming) = endpoint.accept().await {
        // A forged source address can't get past this: the client has to echo a token sent to that address.
        if !incoming.remote_address_validated() {
            let _ = incoming.retry();
            continue;
        }
        if state.connections.load(Relaxed) >= MAX_CONNECTIONS {
            now_and_then(format_args!("refused {} (full: {MAX_CONNECTIONS} connections)", incoming.remote_address().ip()));
            incoming.refuse();
            continue;
        }
        state.connections.fetch_add(1, Relaxed);
        let s = state.clone();
        tokio::spawn(async move {
            let _counted = Counted(&s);
            let _ = client(incoming, &s).await;
        });
    }
}

/// One line per event, to stdout (the service manager keeps it). Never the token; keys only as a short prefix.
/// A broken stdout loses the line rather than stopping the relay.
fn log(line: std::fmt::Arguments) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "nightkite-relay: {line}");
}

/// For refusals that come in floods (the server full, too many hellos): at most one line a second.
fn now_and_then(line: std::fmt::Arguments) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if LAST.swap(now, Relaxed) != now {
        log(line);
    }
}

/// A key as its first four bytes in hex: enough to tell Macs apart in a log, not enough to name one.
fn short(key: &[u8; 32]) -> String {
    key[..4].iter().map(|b| format!("{b:02x}")).collect()
}

fn refuse(conn: &quinn::Connection, why: &'static str) -> io::Error {
    log(format_args!("refused {} ({why})", conn.remote_address().ip()));
    conn.close(1u32.into(), why.as_bytes());
    io::Error::other(why)
}

async fn client(incoming: quinn::Incoming, s: &State) -> io::Result<()> {
    let Some(hello_counted) = Hello::new(s, incoming.remote_address().ip()) else {
        now_and_then(format_args!("refused {} (too many saying hello)", incoming.remote_address().ip()));
        incoming.refuse();
        return Ok(());
    };
    let conn = tokio::time::timeout(WAIT, incoming).await.map_err(io::Error::other)?.map_err(io::Error::other)?;
    let hello = async {
        let (mut tx, mut rx) = conn.accept_bi().await.map_err(io::Error::other)?;
        let mut head = [0u8; 2];
        AsyncReadExt::read_exact(&mut rx, &mut head).await?;
        let mut token = vec![0u8; head[1] as usize];
        AsyncReadExt::read_exact(&mut rx, &mut token).await?;
        if !same(&token, &s.token) {
            return Err(refuse(&conn, "token"));
        }
        let label = match head[0] {
            MAC => prove(&mut tx, &mut rx).await?,
            DEVICE => {
                let mut label = [0u8; 32];
                AsyncReadExt::read_exact(&mut rx, &mut label).await?;
                label
            }
            _ => return Err(refuse(&conn, "role")),
        };
        Ok((head[0], label, tx, rx))
    };
    let (role, label, tx, rx) = match tokio::time::timeout(WAIT, hello).await {
        Ok(r) => r?,
        Err(_) => return Err(refuse(&conn, "slow")),
    };
    drop(hello_counted);
    match role {
        MAC => mac(conn, tx, rx, label, s).await,
        _ => device(conn, tx, rx, label, s).await,
    }
}

/// Compares without stopping at the first difference, so timing doesn't give the token away.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The relay's half of Noise XN: the Mac's public key, once it has shown it holds the private half.
async fn prove(tx: &mut SendStream, rx: &mut RecvStream) -> io::Result<[u8; 32]> {
    let mut hs = snow::Builder::new(PROVE.parse().expect("valid pattern")).build_responder().map_err(io::Error::other)?;
    let mut buf = [0u8; 256];
    hs.read_message(&recv_msg(rx).await?, &mut buf).map_err(io::Error::other)?;
    let n = hs.write_message(&[], &mut buf).map_err(io::Error::other)?;
    send_msg(tx, &buf[..n]).await?;
    hs.read_message(&recv_msg(rx).await?, &mut buf).map_err(io::Error::other)?;
    hs.get_remote_static().and_then(|k| k.try_into().ok()).ok_or_else(|| io::Error::other("no key"))
}

async fn mac(conn: quinn::Connection, mut tx: SendStream, rx: RecvStream, label: [u8; 32], s: &State) -> io::Result<()> {
    let id = s.next.fetch_add(1, Relaxed);
    let older = s.macs.lock().expect("not poisoned").insert(label, (id, conn.clone()));
    let again = older.is_some();
    if let Some((_, older)) = older {
        older.close(2u32.into(), b"replaced");
    }
    log(format_args!("mac {} {} from {}", short(&label), if again { "re-registered" } else { "registered" }, conn.remote_address().ip()));
    let held = async {
        tx.write_all(&[OK]).await?;
        conn.closed().await;
        io::Result::Ok(())
    }
    .await;
    let mut macs = s.macs.lock().expect("not poisoned");
    if macs.get(&label).is_some_and(|(i, _)| *i == id) {
        macs.remove(&label);
        log(format_args!("mac {} gone", short(&label)));
    }
    drop(rx);
    held
}

async fn device(conn: quinn::Connection, mut tx: SendStream, rx: RecvStream, label: [u8; 32], s: &State) -> io::Result<()> {
    let mac = s.macs.lock().expect("not poisoned").get(&label).map(|(_, c)| c.clone());
    let Some(mac) = mac else { return Err(refuse(&conn, "offline")) };
    let Ok(Ok((mac_tx, mac_rx))) = tokio::time::timeout(WAIT, mac.open_bi()).await else { return Err(refuse(&conn, "offline")) };
    tx.write_all(&[OK]).await?;
    log(format_args!("device {} joined mac {}", conn.remote_address().ip(), short(&label)));
    // Either end gone while the other is quiet: the device's connection closing (even after it finished sending),
    // or the Mac stopping its side.
    let mac_stopped = mac_tx.stopped();
    let gone = async {
        let mut mac_stopped = std::pin::pin!(mac_stopped);
        let mut finished = false;
        // A loop, not one select: when the Mac's side finishes (rather than stops), the device's connection closing
        // must still be heard. A single select would wait inside the finished branch and never see it, and the relay
        // would notice the device had gone only at the idle timeout.
        loop {
            tokio::select! {
                _ = conn.closed() => return,
                r = &mut mac_stopped, if !finished => match r {
                    Ok(None) => finished = true, // finished, not stopped: keep listening for the device
                    _ => return,
                },
            }
        }
    };
    if splice(rx, tx, mac_rx, mac_tx, gone).await {
        // Both finished; let the device close, so the last bytes aren't cut off.
        let _ = tokio::time::timeout(WAIT, conn.closed()).await;
    } else {
        conn.close(0u32.into(), b"gone");
    }
    Ok(())
}

/// Copies both ways until both ends finish. If either fails (its connection dropped, or it reset or stopped the
/// stream), or `gone` resolves, both are cut, so each end learns at once that the other has gone. Copies wait on the
/// far end's flow control, so nothing piles up here.
/// ponytail: no idle limit on a pipe; one that holds a connection open with keep-alives needs the token, and a pipe
/// with nothing to say is what a watching phone looks like. Add one if token holders abuse it.
async fn splice(mut device_rx: RecvStream, mut device_tx: SendStream, mut mac_rx: RecvStream, mut mac_tx: SendStream, gone: impl Future<Output = ()>) -> bool {
    let up = async {
        tokio::io::copy(&mut device_rx, &mut mac_tx).await?;
        mac_tx.finish().map_err(io::Error::other)
    };
    let down = async {
        tokio::io::copy(&mut mac_rx, &mut device_tx).await?;
        device_tx.finish().map_err(io::Error::other)
    };
    let clean = tokio::select! {
        r = async { tokio::try_join!(up, down) } => r.is_ok(),
        _ = gone => false,
    };
    if clean {
        return true;
    }
    let _ = mac_tx.reset(0u32.into());
    let _ = mac_rx.stop(0u32.into());
    let _ = device_tx.reset(0u32.into());
    let _ = device_rx.stop(0u32.into());
    false
}

pub fn server_config() -> io::Result<quinn::ServerConfig> {
    let ck = rcgen::generate_simple_self_signed(vec!["loom-relay".into()]).map_err(io::Error::other)?;
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(vec![ck.cert.der().clone()], key.into())
        .map_err(io::Error::other)?;
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls).map_err(io::Error::other)?;
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    let mut transport = transport();
    transport.max_concurrent_bidi_streams(1u8.into());
    config.transport_config(Arc::new(transport));
    Ok(config)
}

/// A peer that went away is noticed within 25 s; keep-alives hold NAT mappings open meanwhile. Small receive windows
/// and no datagrams, so a stranger can make the relay hold little memory (a quarter megabyte at most per connection).
fn transport() -> quinn::TransportConfig {
    let mut t = quinn::TransportConfig::default();
    t.datagram_receive_buffer_size(None);
    t.stream_receive_window((256u32 << 10).into());
    t.receive_window((256u32 << 10).into());
    t.keep_alive_interval(Some(Duration::from_secs(10)));
    t.max_idle_timeout(Some(Duration::from_secs(25).try_into().expect("in range")));
    t.max_concurrent_uni_streams(0u8.into());
    t
}

/// ring, not aws-lc (which needs cmake to build). TLS here only carries QUIC; what it carries is sealed already.
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

// The two ends.

/// A Mac registered with a relay. Each device joined to it arrives as a stream on `conn` (`conn.accept_bi()`): a
/// pipe to that device. It stays registered until `conn` closes.
pub struct Registered {
    pub conn: quinn::Connection,
    _hold: (quinn::Endpoint, SendStream, RecvStream),
}

/// Registers this Mac under its public key, proved with its `private` key.
pub async fn register(server: &Server, private: &[u8]) -> io::Result<Registered> {
    let (endpoint, conn) = connect(server, PIPES).await?;
    let hello = async {
        let (mut tx, mut rx) = conn.open_bi().await.map_err(io::Error::other)?;
        preface(&mut tx, MAC, &server.token).await?;
        let mut hs = snow::Builder::new(PROVE.parse().expect("valid pattern"))
            .local_private_key(private)
            .and_then(|b| b.build_initiator())
            .map_err(io::Error::other)?;
        let mut buf = [0u8; 256];
        let n = hs.write_message(&[], &mut buf).map_err(io::Error::other)?;
        send_msg(&mut tx, &buf[..n]).await?;
        hs.read_message(&recv_msg(&mut rx).await?, &mut buf).map_err(io::Error::other)?;
        let n = hs.write_message(&[], &mut buf).map_err(io::Error::other)?;
        send_msg(&mut tx, &buf[..n]).await?;
        answer(&mut rx).await?;
        io::Result::Ok((tx, rx))
    };
    let (tx, rx) = why(&conn, timed(hello).await).await?;
    Ok(Registered { conn, _hold: (endpoint, tx, rx) })
}

/// A device's pipe to a Mac, through a relay.
pub struct Pipe {
    pub conn: quinn::Connection,
    pub tx: SendStream,
    pub rx: RecvStream,
    _endpoint: quinn::Endpoint,
}

/// Joins the Mac registered under `mac` (its public key).
pub async fn join(server: &Server, mac: &[u8; 32]) -> io::Result<Pipe> {
    let (endpoint, conn) = connect(server, 0).await?;
    let hello = async {
        let (mut tx, mut rx) = conn.open_bi().await.map_err(io::Error::other)?;
        preface(&mut tx, DEVICE, &server.token).await?;
        tx.write_all(mac).await?;
        answer(&mut rx).await?;
        io::Result::Ok((tx, rx))
    };
    let (tx, rx) = why(&conn, timed(hello).await).await?;
    Ok(Pipe { conn, tx, rx, _endpoint: endpoint })
}

async fn timed<T>(hello: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    tokio::time::timeout(WAIT, hello).await.unwrap_or_else(|_| Err(io::Error::other("the relay didn't answer")))
}

/// A failure while saying hello is usually the relay closing the connection: its reason (`token`, `offline`, ...)
/// says more than the broken read does.
async fn why<T>(conn: &quinn::Connection, r: io::Result<T>) -> io::Result<T> {
    let Err(e) = r else { return r };
    match tokio::time::timeout(Duration::from_secs(1), conn.closed()).await {
        // Shown to people: keep a hostile relay's words short and plain.
        Ok(quinn::ConnectionError::ApplicationClosed(c)) => {
            Err(io::Error::other(String::from_utf8_lossy(&c.reason).chars().filter(|c| !c.is_control()).take(60).collect::<String>()))
        }
        _ => Err(e),
    }
}

async fn connect(server: &Server, pipes: u32) -> io::Result<(quinn::Endpoint, quinn::Connection)> {
    let addr = tokio::net::lookup_host((server.host.as_str(), server.port))
        .await?
        .next()
        .ok_or_else(|| io::Error::other(format!("can't find {}", server.host)))?;
    let local = if addr.is_ipv6() { SocketAddr::from(([0u16; 8], 0)) } else { SocketAddr::from(([0, 0, 0, 0], 0)) };
    let endpoint = quinn::Endpoint::client(local)?;
    let mut tls = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCert))
        .with_no_client_auth();
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let mut config = quinn::ClientConfig::new(Arc::new(quinn::crypto::rustls::QuicClientConfig::try_from(tls).map_err(io::Error::other)?));
    let mut transport = transport();
    transport.max_concurrent_bidi_streams(pipes.into());
    config.transport_config(Arc::new(transport));
    let connecting = endpoint.connect_with(config, addr, "loom-relay").map_err(io::Error::other)?;
    let conn = tokio::time::timeout(WAIT, connecting)
        .await
        .map_err(|_| io::Error::other(format!("no answer from {}:{}", server.host, server.port)))?
        .map_err(io::Error::other)?;
    Ok((endpoint, conn))
}

async fn preface(tx: &mut SendStream, role: u8, token: &str) -> io::Result<()> {
    let len = u8::try_from(token.len()).map_err(|_| io::Error::other("token too long"))?;
    tx.write_all(&[role, len]).await?;
    tx.write_all(token.as_bytes()).await?;
    Ok(())
}

async fn answer(rx: &mut RecvStream) -> io::Result<()> {
    let mut k = [0u8; 1];
    AsyncReadExt::read_exact(rx, &mut k).await?;
    if k[0] != OK {
        return Err(io::Error::other("the relay said something unexpected"));
    }
    Ok(())
}

async fn send_msg<W: AsyncWrite + Unpin>(w: &mut W, bytes: &[u8]) -> io::Result<()> {
    let len = u16::try_from(bytes.len()).map_err(|_| io::Error::other("message too long"))?;
    w.write_all(&len.to_le_bytes()).await?;
    w.write_all(bytes).await
}

async fn recv_msg<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 2];
    r.read_exact(&mut len).await?;
    let mut buf = vec![0u8; u16::from_le_bytes(len) as usize];
    r.read_exact(&mut buf).await?;
    Ok(buf)
}

/// Accepts any certificate: the relay's is self-signed, and nothing it carries depends on it.
/// ponytail: so someone on the path can read the token (and use your relay) or hold a Mac's place (which they could
/// do by dropping its packets anyway); they still can't read or change anything. Pin the relay's certificate in
/// the address if that matters.
#[derive(Debug)]
struct AnyCert;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

impl ServerCertVerifier for AnyCert {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        provider().signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_addresses_read_and_write_back() {
        let t = "0123456789abcdef";
        let s: Server = format!("{t}@relay.example.com:9000").parse().unwrap();
        assert_eq!((s.host.as_str(), s.port), ("relay.example.com", 9000));
        assert_eq!(s.to_string(), format!("{t}@relay.example.com:9000"));
        assert_eq!(format!("{t}@10.0.0.2").parse::<Server>().unwrap().port, DEFAULT_PORT);
        let v6: Server = format!("{t}@[::1]:7000").parse().unwrap();
        assert_eq!((v6.host.as_str(), v6.port, v6.to_string()), ("::1", 7000, format!("{t}@[::1]:7000")));
        assert!("short@host".parse::<Server>().is_err(), "a token too short to keep anyone out");
        assert!("relay.example.com".parse::<Server>().is_err(), "no token");
        assert!(format!("{t}@bad host").parse::<Server>().is_err());
        assert!(format!("{t}@host:port").parse::<Server>().is_err());
        assert!("0123456789abcdef#x@host".parse::<Server>().is_err(), "nothing a link would have to escape");
    }
}
