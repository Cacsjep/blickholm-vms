//! The server side of a connection.

use std::sync::Arc;

use bh_model::fingerprint::Fingerprint;
use rustls::ServerConfig;
use rustls::server::NoServerSessionStorage;
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use tokio::net::TcpStream;
use tokio_rustls::TlsAcceptor;

use crate::current::Current;
use crate::error::TlsError;
use crate::identity::Identity;
use crate::info::fingerprint;
use crate::stream::TlsStream;
use crate::verify::{ClientCheck, provider};

/// Accepts encrypted connections. Clones share the certificate, also after `replace`.
#[derive(Clone)]
pub struct Acceptor {
    config: Current<ServerConfig>,
}

impl Acceptor {
    pub fn new(identity: &Identity) -> Result<Self, TlsError> {
        Ok(Self {
            config: Current::new(config(identity.certified())?),
        })
    }

    /// Connections accepted after this show the new certificate; running ones go on.
    pub fn replace(&self, identity: &Identity) -> Result<(), TlsError> {
        self.config.set(config(identity.certified())?);
        Ok(())
    }

    /// Makes the handshake. The fingerprint is that of the client's certificate, whose key the
    /// client has proven to hold; `None` when it showed none, as a browser does. Nothing else
    /// about the certificate is judged here.
    ///
    /// There is no time limit in here: a client that stays silent keeps this waiting, so the
    /// caller sets one.
    pub async fn accept(
        &self,
        tcp: TcpStream,
    ) -> Result<(TlsStream, Option<Fingerprint>), TlsError> {
        let acceptor = TlsAcceptor::from(self.config.get());
        let stream = acceptor
            .accept(tcp)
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

pub(crate) fn config(certified: &Arc<CertifiedKey>) -> Result<ServerConfig, TlsError> {
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|problem| TlsError::Setup {
            said: problem.to_string(),
        })?
        .with_client_cert_verifier(Arc::new(ClientCheck::new()))
        .with_cert_resolver(Arc::new(SingleCertAndKey::from(Arc::clone(certified))));
    // No resumed sessions: a resumed one skips the certificates, and here every connection
    // proves anew who is on the other side.
    config.session_storage = Arc::new(NoServerSessionStorage {});
    config.send_tls13_tickets = 0;
    Ok(config)
}
