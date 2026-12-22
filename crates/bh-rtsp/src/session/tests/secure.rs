//! RTSP inside TLS, against the fake camera with a certificate.

use bh_model::fingerprint::Fingerprint;

use super::*;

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
    assert!(text.contains("the one for secure RTSP"), "{text}");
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
