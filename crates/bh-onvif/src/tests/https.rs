use std::sync::atomic::{AtomicU32, Ordering};

use bh_driver::Fault;
use bh_model::fingerprint::Fingerprint;
use bh_tls::{DeviceTlsError, Identity, load_or_create};
use tokio::net::TcpSocket;

use super::*;
use crate::address::Lock;
use crate::door::{Look, Usual, look};
use crate::http::tls_fault;

/// A certificate of its own for each call.
fn identity() -> Identity {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("bh-onvif-{}-{number}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let made = load_or_create(&folder, &["camera.example".to_owned()]);
    std::fs::remove_dir_all(&folder).unwrap();
    made.unwrap()
}

async fn secure(identity: &Identity, steps: Vec<(&'static str, String)>) -> Fake {
    fake_over(Some(Acceptor::new(identity).unwrap()), steps).await
}

/// Its port refuses every connection for as long as it is held, and nobody else gets it.
fn closed() -> TcpSocket {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    socket
}

#[tokio::test]
async fn the_first_contact_returns_the_certificate_and_all_stays_encrypted() {
    let own = identity();
    // The camera names its services with `http`.
    let mut steps = open_camera();
    let done = soap("<m:SetSynchronizationPointResponse/>");
    steps.push(("POST /media2 ", done));
    let fake = secure(&own, steps).await;
    let camera = fake.connect().await;
    assert_eq!(camera.certificate(), Some(own.fingerprint()));
    assert_eq!(camera.open_because(), None);
    camera.key_frame("p").await.unwrap();
    fake.asked().await;

    let fake = secure(&own, open_camera()).await;
    let mut target = fake.target();
    target.certificate = Some(own.fingerprint().clone());
    Camera::connect(&target).await.unwrap();
    fake.asked().await;
}

#[tokio::test]
async fn another_certificate_is_refused_with_both() {
    let (known, other) = (identity(), identity());
    let fake = secure(&other, open_camera()).await;
    let mut target = fake.target();
    target.certificate = Some(known.fingerprint().clone());
    let failure = Camera::connect(&target).await.unwrap_err();
    assert_eq!(
        failure.fault,
        Fault::TlsChanged {
            expected: known.fingerprint().clone(),
            shown: other.fingerprint().clone(),
        }
    );
    fake.task.abort();
}

#[tokio::test]
async fn without_tls_it_is_http_and_says_why() {
    let fake = fake(open_camera()).await;
    let camera = fake.connect().await;
    assert_eq!(camera.certificate(), None);
    let why = camera.open_because().unwrap();
    assert!(why.contains("does not speak TLS"), "{why}");
    fake.asked().await;
}

#[tokio::test]
async fn without_a_chosen_port_https_comes_first() {
    let own = identity();
    let has = secure(&own, open_camera()).await;
    let has_not = fake(open_camera()).await;
    let mut target = has.target();
    target.port = None;
    let closed = closed();
    let (http, silent) = (4, closed.local_addr().unwrap().port());
    for (https, port, says) in [
        (has.port, has.port, None),
        (has_not.port, http, Some("does not speak TLS")),
        (silent, http, Some("nothing answers")),
    ] {
        let Look { door, problem } = look(&target, Usual { https, http }).await.unwrap();
        assert_eq!(door.port, port);
        assert_eq!(problem.is_some(), https == has_not.port);
        match (&door.lock, says) {
            (Lock::Encrypted(shown), None) => assert_eq!(shown, own.fingerprint()),
            (Lock::Open(why), Some(says)) => assert!(why.contains(says), "{why}"),
            (lock, _) => panic!("{lock:?}"),
        }
    }
    // Who chooses the port for HTTPS gets that or an error.
    target.port = Some(has_not.port);
    let https = has_not.port;
    let chosen = look(&target, Usual { https, http }).await;
    let code = chosen.err().map(|failure| failure.fault.code());
    assert_eq!(code, Some("driver.protocol.other"));
    has.task.abort();
    has_not.task.abort();
}

#[tokio::test]
async fn a_camera_known_with_https_is_never_asked_over_http() {
    let own = identity();
    let closed = closed();
    // It would answer, and its first question would end the task.
    let fake = fake(vec![("", clock("10:11:12"))]).await;
    for (port, certificate) in [
        (fake.port, Some(own.fingerprint().clone())),
        (fake.port, None),
        (closed.local_addr().unwrap().port(), None),
    ] {
        let mut target = fake.target();
        target.port = Some(port);
        target.certificate = certificate;
        target.encrypted = true;
        let failure = Camera::connect(&target).await.unwrap_err();
        assert_eq!(failure.fault.code(), "driver.tls.lost");
    }
    assert!(!fake.task.is_finished());
    fake.task.abort();
}

#[test]
fn each_failed_handshake_has_its_code() {
    let print = |byte: &str| Fingerprint::parse(&byte.repeat(32)).unwrap();
    let said = || "TLS 1.0".to_owned();
    for (error, was_encrypted, code) in [
        (
            DeviceTlsError::TimedOut {
                limit: Duration::from_secs(5),
            },
            true,
            "driver.timeout.tls",
        ),
        (DeviceTlsError::NotTls, false, "driver.protocol.other"),
        (DeviceTlsError::NotTls, true, "driver.tls.lost"),
        (
            DeviceTlsError::Refused { said: said() },
            true,
            "driver.tls.lost",
        ),
        (
            DeviceTlsError::OtherCertificate {
                expected: print("ab"),
                shown: print("cd"),
            },
            true,
            "driver.tls.changed",
        ),
        (
            DeviceTlsError::TooOld { said: said() },
            false,
            "driver.tls.too_old",
        ),
        (
            DeviceTlsError::Failed { said: said() },
            false,
            "driver.tls.refused",
        ),
    ] {
        assert_eq!(tls_fault(error, 443, was_encrypted).code(), code);
    }
}
