//! Against our own server side and against plain TCP, on the loopback address.

use std::sync::Arc;
use std::time::Duration;

use bh_model::fingerprint::Fingerprint;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::version::{TLS12, TLS13};
use rustls::{ServerConfig, SupportedProtocolVersion};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsAcceptor;

use fixtures::{RSA_CERT, RSA_KEY, SHORT_CERT, VERSION_1_CERT};

use super::{DeviceTlsError, connect_device, server_name};
use crate::Acceptor;
use crate::client::unused_name;
use crate::info::fingerprint;
use crate::tests::{identity, say, sockets, stolen};
use crate::verify::provider;

mod fixtures;

const LIMIT: Duration = Duration::from_secs(10);

/// A camera that speaks one TLS version.
fn camera(
    version: &'static SupportedProtocolVersion,
    certified: &Arc<CertifiedKey>,
) -> TlsAcceptor {
    let config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[version])
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(SingleCertAndKey::from(Arc::clone(certified))));
    TlsAcceptor::from(Arc::new(config))
}

/// The error for a device that answers the first message with these bytes and then waits, or
/// closes when there are none.
async fn answered(bytes: &[u8], remembered: Option<&Fingerprint>) -> DeviceTlsError {
    let (near, mut far) = sockets().await;
    let device = async {
        let mut hello = [0; 4096];
        assert!(far.read(&mut hello).await.unwrap() > 0);
        if bytes.is_empty() {
            drop(far);
            return None;
        }
        far.write_all(bytes).await.unwrap();
        Some(far)
    };
    let (_open, connected) = tokio::join!(
        device,
        connect_device(near, "camera.example", remembered, LIMIT)
    );
    connected.err().unwrap()
}

#[tokio::test]
async fn the_first_contact_returns_the_fingerprint_and_it_connects_again() {
    let own = identity("camera.example");
    let acceptor = Acceptor::new(&own).unwrap();
    for remembered in [None, Some(own.fingerprint())] {
        let (near, far) = sockets().await;
        // The name is another one than in the certificate.
        let (accepted, connected) = tokio::join!(
            acceptor.accept(far),
            connect_device(near, "192.0.2.7", remembered, LIMIT)
        );
        let (mut served, _) = accepted.unwrap();
        let (mut stream, shown) = connected.unwrap();
        assert_eq!(&shown, own.fingerprint());
        say(&mut stream, &mut served, "question").await;
        say(&mut served, &mut stream, "answer").await;
    }
}

#[tokio::test]
async fn another_certificate_is_refused_with_both_fingerprints() {
    let (known, other) = (identity("known.example"), identity("other.example"));
    for version in [&TLS12, &TLS13] {
        let device = camera(version, other.certified());
        let (near, far) = sockets().await;
        let (accepted, connected) = tokio::join!(
            device.accept(far),
            connect_device(near, "camera.example", Some(known.fingerprint()), LIMIT)
        );
        assert!(accepted.is_err());
        assert_eq!(
            connected.err(),
            Some(DeviceTlsError::OtherCertificate {
                expected: known.fingerprint().clone(),
                shown: other.fingerprint().clone(),
            }),
            "{version:?}"
        );
    }
}

#[tokio::test]
async fn a_copied_certificate_without_its_key_is_refused() {
    let own = identity("camera.example");
    for version in [&TLS12, &TLS13] {
        let thief = camera(version, &stolen(&own));
        let (near, far) = sockets().await;
        let (_, connected) = tokio::join!(
            thief.accept(far),
            connect_device(near, "camera.example", Some(own.fingerprint()), LIMIT)
        );
        let error = connected.err().unwrap();
        assert!(
            matches!(&error, DeviceTlsError::Failed { said } if said.contains("BadSignature")),
            "{version:?}: {error:?}"
        );
    }
}

/// One of the certificates with `RSA_KEY`.
fn rsa(cert: &str) -> Arc<CertifiedKey> {
    let key = PrivateKeyDer::from_pem_slice(RSA_KEY.as_bytes()).unwrap();
    let key = provider().key_provider.load_private_key(key).unwrap();
    let cert = CertificateDer::from_pem_slice(cert.as_bytes()).unwrap();
    Arc::new(CertifiedKey::new(vec![cert], key))
}

#[tokio::test]
async fn an_rsa_key_and_a_certificate_of_version_1_are_accepted() {
    for cert in [RSA_CERT, VERSION_1_CERT] {
        let own = rsa(cert);
        let expected = fingerprint(&own.cert[0]).unwrap();
        for version in [&TLS12, &TLS13] {
            let device = camera(version, &own);
            let (near, far) = sockets().await;
            let (accepted, connected) = tokio::join!(
                device.accept(far),
                connect_device(near, "camera.example", Some(&expected), LIMIT)
            );
            let shown = connected.map(|(_, shown)| shown);
            assert_eq!(shown, Ok(expected.clone()), "{version:?}: {cert}");
            accepted.unwrap();
        }
    }
}

/// The device signs with the longer key, because ring does not sign with a short one either.
/// For the client that is a signature it cannot verify, as with the real short key.
#[tokio::test]
async fn a_short_rsa_key_is_too_old() {
    let own = rsa(SHORT_CERT);
    for version in [&TLS12, &TLS13] {
        let device = camera(version, &own);
        let (near, far) = sockets().await;
        let (_, connected) = tokio::join!(
            device.accept(far),
            connect_device(near, "camera.example", None, LIMIT)
        );
        let error = connected.err().unwrap();
        assert!(
            matches!(&error, DeviceTlsError::TooOld { said } if said.contains("1024 bits")),
            "{version:?}: {error:?}"
        );
    }
}

#[tokio::test]
async fn a_plain_server_does_not_speak_tls() {
    let known = identity("camera.example");
    for bytes in [
        b"RTSP/1.0 400 Bad Request\r\n\r\n".as_slice(),
        b"HTTP/1.1 400 Bad Request\r\n\r\n",
        b"",
    ] {
        assert_eq!(answered(bytes, None).await, DeviceTlsError::NotTls);
        // A device known as encrypted: nothing that invites to go on without.
        let error = answered(bytes, Some(known.fingerprint())).await;
        assert!(matches!(error, DeviceTlsError::Refused { .. }), "{error:?}");
    }
}

#[tokio::test]
async fn a_handshake_that_breaks_after_the_first_answer_is_not_plain_text() {
    // The head of a message whose rest never comes, and one that rustls cannot read.
    for bytes in [[0x16_u8, 3, 3, 0, 42], [0x16, 9, 9, 0, 1]] {
        let (near, mut far) = sockets().await;
        let device = async {
            let mut hello = [0; 4096];
            assert!(far.read(&mut hello).await.unwrap() > 0);
            far.write_all(&bytes).await.unwrap();
            drop(far);
        };
        let ((), connected) =
            tokio::join!(device, connect_device(near, "camera.example", None, LIMIT));
        let error = connected.err().unwrap();
        assert!(matches!(error, DeviceTlsError::Failed { .. }), "{error:?}");
    }
}

#[tokio::test]
async fn an_old_device_is_named_as_such() {
    // The server's first message in TLS 1.0: version, 32 random bytes, no session, a cipher, no
    // compression.
    let mut hello = vec![0x16, 3, 1, 0, 42, 2, 0, 0, 38, 3, 1];
    hello.extend([7; 32]);
    hello.extend([0, 0, 0x2f, 0]);
    // The alerts "protocol version" and "handshake failure".
    let version = vec![0x15, 3, 1, 0, 2, 2, 70];
    let no_cipher = vec![0x15, 3, 3, 0, 2, 2, 40];
    for (bytes, says) in [
        (hello, "TLS 1.1 or older"),
        (version, "ProtocolVersion"),
        (no_cipher, "HandshakeFailure"),
    ] {
        let error = answered(&bytes, None).await;
        assert!(
            matches!(&error, DeviceTlsError::TooOld { said } if said.contains(says)),
            "{error:?}"
        );
    }
}

#[tokio::test]
async fn a_silent_device_runs_into_the_time_limit() {
    let (near, _far) = sockets().await;
    let limit = Duration::from_millis(50);
    let connected = connect_device(near, "camera.example", None, limit).await;
    assert_eq!(connected.err(), Some(DeviceTlsError::TimedOut { limit }));
}

#[test]
fn what_is_no_server_name_is_left_out() {
    assert_eq!(server_name("camera.example").to_str(), "camera.example");
    assert_eq!(server_name("[2001:db8::7]"), server_name("2001:db8::7"));
    assert_ne!(server_name("2001:db8::7"), unused_name());
    assert_eq!(server_name("not a name"), unused_name());
}
