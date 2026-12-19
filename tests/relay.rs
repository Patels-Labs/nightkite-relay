// SPDX-License-Identifier: MIT
//! The relay with a fake Mac and fake devices, all on 127.0.0.1.

use std::time::Duration;

use nightkite_relay::{PROVE, Server, join, register};

const TOKEN: &str = "test-token-0123456789";

async fn relay() -> Server {
    let endpoint = quinn::Endpoint::server(nightkite_relay::server_config().unwrap(), "127.0.0.1:0".parse().unwrap()).unwrap();
    let port = endpoint.local_addr().unwrap().port();
    tokio::spawn(nightkite_relay::serve(endpoint, TOKEN.into()));
    Server { token: TOKEN.into(), host: "127.0.0.1".into(), port }
}

fn keys() -> snow::Keypair {
    snow::Builder::new(PROVE.parse().unwrap()).generate_keypair().unwrap()
}

fn key(k: &snow::Keypair) -> [u8; 32] {
    k.public.clone().try_into().unwrap()
}

/// Generous, so a loaded machine doesn't fail it, and it says which line it was waiting on: that's how a rare hang
/// (the relay deaf to a device leaving after the Mac's side finished) was found.
#[track_caller]
fn soon<F: Future>(f: F) -> impl Future<Output = F::Output> {
    let at = std::panic::Location::caller();
    async move { tokio::time::timeout(Duration::from_secs(15), f).await.unwrap_or_else(|_| panic!("took too long, waiting at {at}")) }
}

#[tokio::test]
async fn a_device_reaches_its_mac_and_bytes_cross_both_ways() {
    let server = relay().await;
    let mac = keys();
    let reg = register(&server, &mac.private).await.unwrap();
    // The Mac echoes whatever a device sends.
    let conn = reg.conn.clone();
    tokio::spawn(async move {
        while let Ok((mut tx, mut rx)) = conn.accept_bi().await {
            tokio::spawn(async move {
                tokio::io::copy(&mut rx, &mut tx).await.unwrap();
                tx.finish().unwrap();
                let _ = tx.stopped().await;
            });
        }
    });
    let mut pipe = join(&server, &key(&mac)).await.unwrap();
    // Bigger than any window, so it only crosses if the copies wait on each other.
    let sent: Vec<u8> = (0..4 << 20).map(|i| (i % 251) as u8).collect();
    let mut tx = pipe.tx;
    let sending = sent.clone();
    tokio::spawn(async move {
        tx.write_all(&sending).await.unwrap();
        tx.finish().unwrap();
        let _ = tx.stopped().await;
    });
    let got = soon(pipe.rx.read_to_end(8 << 20)).await.unwrap();
    assert!(got == sent, "the same bytes came back ({} of {})", got.len(), sent.len());
}

#[tokio::test]
async fn strangers_and_macs_that_arent_there_are_refused() {
    let server = relay().await;
    let wrong = Server { token: "not-the-token-at-all".into(), ..server.clone() };
    let mac = keys();
    assert_eq!(register(&wrong, &mac.private).await.err().unwrap().to_string(), "token");
    assert_eq!(join(&wrong, &key(&mac)).await.err().unwrap().to_string(), "token");
    assert_eq!(join(&server, &key(&mac)).await.err().unwrap().to_string(), "offline", "not registered yet");
    let reg = register(&server, &mac.private).await.unwrap();
    reg.conn.close(0u32.into(), b"bye");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(join(&server, &key(&mac)).await.err().unwrap().to_string(), "offline", "gone again");
}

#[tokio::test]
async fn a_newer_registration_takes_over_from_an_older_one() {
    let server = relay().await;
    let mac = keys();
    let old = register(&server, &mac.private).await.unwrap();
    let new = register(&server, &mac.private).await.unwrap();
    match soon(old.conn.closed()).await {
        quinn::ConnectionError::ApplicationClosed(c) => assert_eq!(&c.reason[..], b"replaced"),
        e => panic!("closed for another reason: {e}"),
    }
    let mut pipe = join(&server, &key(&mac)).await.unwrap();
    pipe.tx.write_all(b"hi").await.unwrap();
    let (_, mut rx) = soon(new.conn.accept_bi()).await.unwrap();
    let mut hi = [0u8; 2];
    rx.read_exact(&mut hi).await.unwrap();
    assert_eq!(&hi, b"hi", "the device reached the newer one");
}

#[tokio::test]
async fn when_one_end_goes_the_other_hears_at_once() {
    let server = relay().await;
    let mac = keys();
    let reg = register(&server, &mac.private).await.unwrap();

    // A device that vanishes: the Mac's stream is stopped, though the Mac was only waiting to write.
    let mut pipe = join(&server, &key(&mac)).await.unwrap();
    pipe.tx.write_all(b"P").await.unwrap();
    let (tx, _rx) = soon(reg.conn.accept_bi()).await.unwrap();
    pipe.conn.close(0u32.into(), b"gone");
    assert!(soon(tx.stopped()).await.is_ok_and(|c| c.is_some()), "stopped by the relay");

    // A device that finished sending, then vanished: noticed too, though nothing is left to read from it.
    let mut pipe = join(&server, &key(&mac)).await.unwrap();
    pipe.tx.write_all(b"P").await.unwrap();
    pipe.tx.finish().unwrap();
    let (tx, mut rx) = soon(reg.conn.accept_bi()).await.unwrap();
    assert_eq!(soon(rx.read_to_end(8)).await.unwrap(), b"P");
    // Let the relay's finished stream to the Mac be acknowledged before the device goes: the order that once left the
    // relay deaf to the device leaving (it waited inside the finished branch) until the idle timeout.
    tokio::time::sleep(Duration::from_millis(300)).await;
    pipe.conn.close(0u32.into(), b"gone");
    assert!(soon(tx.stopped()).await.is_ok_and(|c| c.is_some()), "stopped by the relay");

    // A Mac that drops a device: the device's read fails rather than hanging.
    let mut pipe = join(&server, &key(&mac)).await.unwrap();
    pipe.tx.write_all(b"C").await.unwrap();
    let (mut tx, mut rx) = soon(reg.conn.accept_bi()).await.unwrap();
    tx.reset(0u32.into()).unwrap();
    rx.stop(0u32.into()).unwrap();
    let mut buf = [0u8; 1];
    assert!(soon(pipe.rx.read(&mut buf)).await.is_err(), "the device learns the Mac let it go");
}
