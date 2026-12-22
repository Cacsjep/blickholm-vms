//! RTSP inside TLS and through HTTPS, against the fake camera with a certificate.

use bh_model::fingerprint::Fingerprint;

use super::*;
use crate::{connect_encrypted, encrypted_ways};

const SCRIPT: Script = Script {
    challenge: Some(DIGEST),
    ..Script::USUAL
};

fn secure(port: u16) -> Target {
    Target {
        transport: Transport::Secure { port },
        ..target(port)
    }
}

#[tokio::test]
async fn frames_come_inside_tls_and_the_certificate_is_told() {
    let camera = Camera::secure(SCRIPT).await;
    let own = camera.certificate().unwrap().clone();
    // The first contact, and then with what was remembered.
    for remembered in [None, Some(&own)] {
        let described = connect_secure(secure(camera.port), remembered)
            .await
            .unwrap();
        assert_eq!(described.certificate(), Some(&own));
        let track = described.video().unwrap();
        let sink = Arc::new(Collector::default());
        let to = Arc::clone(&sink);
        let mut session = described.prepare(&track, to).await.unwrap();
        assert_eq!(session.certificate(), Some(&own));
        for _ in 0..2 {
            session.start(LONG).await.unwrap();
            session.pause().await.unwrap();
        }
        assert_eq!(sink.starts()[0], StartPoint::Clean);
        let in_use = session.transport();
        let transport = Transport::Secure { port: camera.port };
        assert_eq!((in_use.transport, in_use.changed), (transport, None));
        session.end().await;
    }
    // Nothing went over UDP.
    assert_eq!(camera.count("HOLE"), 0);
}

#[tokio::test]
async fn a_session_that_connects_anew_stays_encrypted() {
    let camera = Camera::secure(Script {
        pause: Pause::Closes,
        ..SCRIPT
    })
    .await;
    let described = connect_secure(secure(camera.port), None).await.unwrap();
    let track = described.video().unwrap();
    let sink = Arc::new(Collector::default());
    let mut session = described.prepare(&track, sink).await.unwrap();
    session.start(LONG).await.unwrap();
    assert_eq!(session.certificate(), camera.certificate());
}

#[tokio::test]
async fn another_certificate_is_refused_before_anything_is_sent() {
    let camera = Camera::secure(SCRIPT).await;
    let known = Fingerprint::parse(&"ab".repeat(32)).unwrap();
    let refused = connect_secure(secure(camera.port), Some(&known)).await;
    let changed = Fault::TlsChanged {
        expected: known,
        shown: camera.certificate().unwrap().clone(),
    };
    assert_eq!(refused.err().unwrap().fault(), &changed);
    assert!(camera.methods().is_empty());
}

#[tokio::test]
async fn a_camera_without_tls_gives_no_connection() {
    let camera = Camera::new(SCRIPT).await;
    let refused = connect_secure(secure(camera.port), None).await;
    let refused = refused.err().unwrap();
    assert_eq!(refused.fault().code(), "driver.protocol.other");
    let text = refused.to_string();
    assert!(text.contains("choose another transport"), "{text}");

    // One that was encrypted before is not to be used without: no such advice.
    let known = Fingerprint::parse(&"ab".repeat(32)).unwrap();
    let refused = connect_secure(secure(camera.port), Some(&known)).await;
    let refused = refused.err().unwrap();
    assert_eq!(refused.fault().code(), "driver.tls.lost");
    let text = refused.to_string();
    assert!(text.contains("is not TLS"), "{text}");
    assert!(!text.contains("another transport"), "{text}");
    assert!(camera.methods().is_empty());
}

/// Whoever forgets the certificate, or names another transport, learns it at once.
#[tokio::test]
async fn the_two_ways_to_connect_are_not_mixed_up() {
    let camera = Camera::secure(SCRIPT).await;
    let without = connect(secure(camera.port)).await;
    assert_eq!(code(without), "driver.internal");
    let plain = connect_secure(target(camera.port), None).await;
    assert_eq!(code(plain), "driver.internal");
    assert!(camera.methods().is_empty());
}

/// One that nobody listens at any more.
fn closed() -> u16 {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    free.local_addr().unwrap().port()
}

fn both(secure: u16, https: u16) -> [Transport; 2] {
    let secure = Transport::Secure { port: secure };
    [secure, Transport::Https { port: https }]
}

#[test]
fn the_ways_begin_where_the_device_is_known_to_answer() {
    assert_eq!(encrypted_ways(None), both(322, 443));
    let [secure, https] = both(322, 8443);
    assert_eq!(encrypted_ways(Some(8443)), [https, secure]);
}

#[tokio::test]
async fn the_tunnel_is_taken_when_there_is_no_rtsps() {
    let camera = Camera::secure(SCRIPT).await;
    let own = camera.certificate().unwrap();
    let ways = both(closed(), camera.port);
    let described = connect_encrypted(target(camera.port), &ways, Some(own)).await;
    let described = described.unwrap();
    assert_eq!(described.transport(), ways[1]);
    assert_eq!(described.certificate(), Some(own));
    let track = described.video().unwrap();
    let sink = Arc::new(Collector::default());
    let to = Arc::clone(&sink);
    let mut session = described.prepare(&track, to).await.unwrap();
    assert_eq!(session.transport().transport, ways[1]);
    // Until the requests need a second POST.
    let mut starts = 0;
    while camera.count("POST") < 2 {
        assert!(starts < 200, "one POST carried everything");
        session.start(LONG).await.unwrap();
        session.pause().await.unwrap();
        starts += 1;
    }
    session.start(LONG).await.unwrap();
    assert_eq!(sink.starts()[0], StartPoint::Clean);
    session.end().await;
    assert_eq!(camera.count("HOLE"), 0);
}

#[tokio::test]
async fn rtsps_is_taken_when_there_is_no_https() {
    let camera = Camera::secure(SCRIPT).await;
    let plain = Camera::new(SCRIPT).await;
    let [secure, https] = both(camera.port, plain.port);
    let described = connect_encrypted(target(camera.port), &[https, secure], None).await;
    assert_eq!(described.unwrap().transport(), secure);
    assert!(plain.methods().is_empty());
}

/// Neither is the other way tried.
#[tokio::test]
async fn another_certificate_ends_the_tunnel_at_once() {
    let camera = Camera::secure(SCRIPT).await;
    let other = Camera::secure(SCRIPT).await;
    let [secure, https] = both(other.port, camera.port);
    let known = other.certificate();
    let refused = connect_encrypted(target(camera.port), &[https, secure], known).await;
    assert_eq!(code(refused), "driver.tls.changed");
    assert!(camera.methods().is_empty());
    assert!(other.methods().is_empty());
}

/// Also at the first contact, when no certificate is known yet.
#[tokio::test]
async fn both_connections_of_the_tunnel_show_the_same_certificate() {
    let camera = Camera::exchanged(Script::USUAL).await;
    let https = Transport::Https { port: camera.port };
    let refused = connect_encrypted(target(camera.port), &[https], None).await;
    assert_eq!(code(refused), "driver.tls.changed");
    assert_eq!(camera.methods(), ["GET"]);
}

#[tokio::test]
async fn one_error_names_both_ways_that_failed() {
    let ways = both(closed(), closed());
    let known = Fingerprint::parse(&"ab".repeat(32)).unwrap();
    for (remembered, expected) in [
        (None, "driver.tls.refused"),
        (Some(&known), "driver.tls.lost"),
    ] {
        let refused = connect_encrypted(target(1), &ways, remembered).await;
        let refused = refused.err().unwrap();
        assert_eq!(refused.fault().code(), expected);
        let text = refused.to_string();
        for (name, way) in ["RTSPS", "RTSP over HTTPS"].into_iter().zip(ways) {
            let (Transport::Secure { port } | Transport::Https { port }) = way else {
                unreachable!()
            };
            let part = format!("{name} (port {port} is closed)");
            assert!(text.contains(&part), "{text}");
        }
    }
}
