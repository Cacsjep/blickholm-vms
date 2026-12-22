//! The server side of a connection. The first message of a caller says whether it is one of our
//! services or somebody else, and only a service is asked for its certificate.

use std::sync::Arc;

use bh_model::fingerprint::Fingerprint;
use rustls::ServerConfig;
use rustls::server::{ClientHello, NoServerSessionStorage};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use tokio::net::TcpStream;
use tokio_rustls::LazyConfigAcceptor;

use crate::PEER_PROTOCOL;
use crate::current::Current;
use crate::error::TlsError;
use crate::identity::Identity;
use crate::info::fingerprint;
use crate::stream::TlsStream;
use crate::verify::{ClientCheck, provider};

/// Accepts encrypted connections. Clones share the certificate, also after `replace`.
#[derive(Clone)]
pub struct Acceptor {
    configs: Current<Configs>,
}

impl Acceptor {
    pub fn new(identity: &Identity) -> Result<Self, TlsError> {
        Ok(Self {
            configs: Current::new(Configs::new(identity.certified())?),
        })
    }

    /// Connections accepted after this show the new certificate; running ones go on.
    pub fn replace(&self, identity: &Identity) -> Result<(), TlsError> {
        self.configs.set(Configs::new(identity.certified())?);
        Ok(())
    }

    /// Makes the handshake. The fingerprint is that of the client's certificate, whose key the
    /// client has proven to hold; `None` when it showed none, as a browser, which is not asked.
    /// Nothing else about the certificate is judged here.
    ///
    /// There is no time limit in here: a client that stays silent keeps this waiting, so the
    /// caller sets one.
    pub async fn accept(
        &self,
        tcp: TcpStream,
    ) -> Result<(TlsStream, Option<Fingerprint>), TlsError> {
        let start = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp)
            .await
            .map_err(|source| TlsError::Handshake { source })?;
        let config = self.configs.get().fitting(&start.client_hello());
        let stream = start
            .into_stream(config)
            .await
            .map_err(|source| TlsError::Handshake { source })?;
        let peer = stream
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|chain| chain.first())
            .map(|own| fingerprint(own))
            .transpose()?;
        Ok((TlsStream::new(stream.into()), peer))
    }
}

/// One certificate, prepared for both kinds of caller.
struct Configs {
    service: Arc<ServerConfig>,
    browser: Arc<ServerConfig>,
}

impl Configs {
    fn new(certified: &Arc<CertifiedKey>) -> Result<Self, TlsError> {
        Ok(Self {
            service: Arc::new(config(certified, Kind::Service)?),
            browser: Arc::new(config(certified, Kind::Browser)?),
        })
    }

    fn fitting(&self, hello: &ClientHello<'_>) -> Arc<ServerConfig> {
        let service = hello
            .alpn()
            .is_some_and(|mut offered| offered.any(|protocol| protocol == PEER_PROTOCOL));
        if service {
            Arc::clone(&self.service)
        } else {
            Arc::clone(&self.browser)
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// Offers `PEER_PROTOCOL` and is asked for its certificate.
    Service,
    /// Everybody else. A browser that is asked lets the person choose a certificate before it
    /// shows the page, or waits for ever when there is no person.
    Browser,
}

pub(crate) fn config(certified: &Arc<CertifiedKey>, kind: Kind) -> Result<ServerConfig, TlsError> {
    let builder = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|problem| TlsError::Setup {
            said: problem.to_string(),
        })?;
    let (builder, protocol) = match kind {
        Kind::Service => (
            builder.with_client_cert_verifier(Arc::new(ClientCheck::new())),
            PEER_PROTOCOL,
        ),
        Kind::Browser => (builder.with_no_client_auth(), b"http/1.1".as_slice()),
    };
    let mut config =
        builder.with_cert_resolver(Arc::new(SingleCertAndKey::from(Arc::clone(certified))));
    config.alpn_protocols = vec![protocol.to_vec()];
    // No resumed sessions: a resumed one skips the certificates, and here every connection
    // proves anew who is on the other side.
    config.session_storage = Arc::new(NoServerSessionStorage {});
    config.send_tls13_tickets = 0;
    Ok(config)
}
