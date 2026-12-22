//! Both sides together, over real TCP connections on the loopback address.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustls::client::ResolvesClientCert;
use rustls::sign::CertifiedKey;
use rustls::version::{TLS12, TLS13};
use rustls::{ClientConfig, SignatureScheme};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use crate::verify::{ServerCheck, provider};
use crate::{
    Acceptor, Connector, Identity, PEER_PROTOCOL, TlsError, TlsStream, Trust, client, make, server,
};

pub(crate) fn identity(name: &str) -> Identity {
    let pair = make::self_signed(&[name.to_owned()], 0, 60).unwrap();
    pair.identity().unwrap()
}

/// The certificate of `shown` with the key of somebody else.
pub(crate) fn stolen(shown: &Identity) -> Arc<CertifiedKey> {
    let thief = identity("thief.example");
    Arc::new(CertifiedKey::new(
        shown.certified().cert.clone(),
        thief.certified().key.clone(),
    ))
}

/// The certificate store of a client. rustls looks into it only when the server has sent a
/// certificate request, so `asked` says whether there was one.
#[derive(Debug)]
struct Store {
    own: Arc<CertifiedKey>,
    asked: AtomicBool,
}

impl ResolvesClientCert for Store {
    fn resolve(&self, _: &[&[u8]], _: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        self.asked.store(true, Ordering::Relaxed);
        Some(Arc::clone(&self.own))
    }

    fn has_certs(&self) -> bool {
        true
    }
}

/// The client's and the server's end of one TCP connection.
pub(crate) async fn sockets() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (client, accepted) = tokio::join!(TcpStream::connect(address), listener.accept());
    (client.unwrap(), accepted.unwrap().0)
}

pub(crate) async fn say(from: &mut TlsStream, to: &mut TlsStream, text: &str) {
    from.write_all(text.as_bytes()).await.unwrap();
    from.flush().await.unwrap();
    let mut heard = vec![0; text.len()];
    to.read_exact(&mut heard).await.unwrap();
    assert_eq!(heard, text.as_bytes());
}

#[tokio::test]
async fn both_sides_see_each_other() {
    let (management, recording) = (
        identity("management.example"),
        identity("recording.example"),
    );
    let acceptor = Acceptor::new(&management).unwrap();
    let connector = Connector::new(&recording).unwrap();
    for trust in [
        Trust::Pinned(management.fingerprint().clone()),
        Trust::FirstContact,
    ] {
        let (near, far) = sockets().await;
        let (accepted, connected) =
            tokio::join!(acceptor.accept(far), connector.connect(near, &trust));
        let (mut served, client) = accepted.unwrap();
        let (mut stream, server) = connected.unwrap();
        assert_eq!(client.as_ref(), Some(recording.fingerprint()));
        assert_eq!(&server, management.fingerprint());
        say(&mut stream, &mut served, "question").await;
        say(&mut served, &mut stream, "answer").await;
    }
}

#[tokio::test]
async fn a_pinned_connect_refuses_another_certificate() {
    let (known, other) = (identity("known.example"), identity("other.example"));
    let acceptor = Acceptor::new(&other).unwrap();
    let connector = Connector::new(&identity("recording.example")).unwrap();
    let trust = Trust::Pinned(known.fingerprint().clone());
    let (near, far) = sockets().await;
    let (accepted, connected) = tokio::join!(acceptor.accept(far), connector.connect(near, &trust));
    assert!(accepted.is_err());
    let Err(TlsError::OtherCertificate { expected, shown }) = connected else {
        panic!("the connection was not refused for its certificate");
    };
    assert_eq!(&expected, known.fingerprint());
    assert_eq!(&shown, other.fingerprint());
}

#[tokio::test]
async fn a_client_without_a_certificate_is_accepted() {
    let management = identity("management.example");
    let acceptor = Acceptor::new(&management).unwrap();
    // Also one that says it is a service.
    for offered in [vec![], vec![PEER_PROTOCOL.to_vec()]] {
        let mut config = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(ServerCheck::new(None)))
            .with_no_client_auth();
        config.alpn_protocols = offered;
        let connector = TlsConnector::from(Arc::new(config));
        let (near, far) = sockets().await;
        let (accepted, connected) = tokio::join!(
            acceptor.accept(far),
            connector.connect(client::unused_name(), near)
        );
        connected.unwrap();
        let (_served, client) = accepted.unwrap();
        assert_eq!(client, None);
    }
}

#[tokio::test]
async fn only_a_service_is_asked_for_its_certificate() {
    let own = identity("own.example");
    let acceptor = Acceptor::new(&identity("management.example")).unwrap();
    let (h2, http1) = (b"h2".as_slice(), b"http/1.1".as_slice());
    for version in [&TLS12, &TLS13] {
        // What the client offers, what the server chooses, whether it asks. The last row shows
        // that the store does notice a request.
        for (offered, chosen, asks) in [
            (vec![h2, http1], Some(http1), false),
            (vec![], None, false),
            (vec![PEER_PROTOCOL], Some(PEER_PROTOCOL), true),
        ] {
            let store = Arc::new(Store {
                own: Arc::clone(own.certified()),
                asked: AtomicBool::new(false),
            });
            let mut config = ClientConfig::builder_with_provider(provider())
                .with_protocol_versions(&[version])
                .unwrap()
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(ServerCheck::new(None)))
                .with_client_cert_resolver(store.clone());
            config.alpn_protocols = offered.iter().map(|name| name.to_vec()).collect();
            let connector = TlsConnector::from(Arc::new(config));
            let (near, far) = sockets().await;
            let (accepted, connected) = tokio::join!(
                acceptor.accept(far),
                connector.connect(client::unused_name(), near)
            );
            let stream = connected.unwrap();
            let (_served, client) = accepted.unwrap();
            assert_eq!(stream.get_ref().1.alpn_protocol(), chosen);
            assert_eq!(store.asked.load(Ordering::Relaxed), asks, "{version:?}");
            assert_eq!(client.as_ref(), asks.then(|| own.fingerprint()));
        }
    }
}

#[tokio::test]
async fn a_replaced_certificate_is_shown_to_new_connections() {
    let (old, new) = (identity("old.example"), identity("new.example"));
    let acceptor = Acceptor::new(&old).unwrap();
    let connector = Connector::new(&old).unwrap();

    let (near, far) = sockets().await;
    let (accepted, connected) = tokio::join!(
        acceptor.accept(far),
        connector.connect(near, &Trust::FirstContact)
    );
    let (mut served, _) = accepted.unwrap();
    let (mut running, shown) = connected.unwrap();
    assert_eq!(&shown, old.fingerprint());

    acceptor.clone().replace(&new).unwrap();
    connector.clone().replace(&new).unwrap();

    let (near, far) = sockets().await;
    let (accepted, connected) = tokio::join!(
        acceptor.accept(far),
        connector.connect(near, &Trust::FirstContact)
    );
    assert_eq!(accepted.unwrap().1.as_ref(), Some(new.fingerprint()));
    assert_eq!(&connected.unwrap().1, new.fingerprint());

    // The connection from before goes on.
    say(&mut running, &mut served, "still here").await;
}

#[tokio::test]
async fn a_server_without_the_key_of_its_certificate_is_refused() {
    let management = identity("management.example");
    let config = server::config(&stolen(&management), server::Kind::Service).unwrap();
    let imposter = TlsAcceptor::from(Arc::new(config));
    let connector = Connector::new(&identity("recording.example")).unwrap();
    let trust = Trust::Pinned(management.fingerprint().clone());
    let (near, far) = sockets().await;
    let (_, connected) = tokio::join!(imposter.accept(far), connector.connect(near, &trust));
    assert!(matches!(connected, Err(TlsError::Handshake { .. })));
}

#[tokio::test]
async fn a_client_without_the_key_of_its_certificate_is_refused() {
    let recording = identity("recording.example");
    let acceptor = Acceptor::new(&identity("management.example")).unwrap();
    let imposter = TlsConnector::from(Arc::new(client::config(&stolen(&recording)).unwrap()));
    let (near, far) = sockets().await;
    let (accepted, _) = tokio::join!(
        acceptor.accept(far),
        imposter.connect(client::unused_name(), near)
    );
    assert!(matches!(accepted, Err(TlsError::Handshake { .. })));
}
