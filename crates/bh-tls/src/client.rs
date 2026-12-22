//! The client side of a connection.

use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;

use bh_model::fingerprint::Fingerprint;
use rustls::ClientConfig;
use rustls::client::Resumption;
use rustls::pki_types::ServerName;
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::PEER_PROTOCOL;
use crate::current::Current;
use crate::error::TlsError;
use crate::identity::Identity;
use crate::stream::TlsStream;
use crate::verify::{ServerCheck, provider};

/// Which server certificate is welcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    /// Exactly the certificate with this fingerprint.
    Pinned(Fingerprint),
    /// Any certificate; the caller stores its fingerprint and pins it from then on.
    FirstContact,
}

/// Makes encrypted connections and shows this service's certificate to the servers. Clones
/// share the certificate, also after `replace`.
#[derive(Clone)]
pub struct Connector {
    config: Current<ClientConfig>,
}

impl Connector {
    pub fn new(identity: &Identity) -> Result<Self, TlsError> {
        Ok(Self {
            config: Current::new(config(identity.certified())?),
        })
    }

    /// Connections made after this show the new certificate; running ones go on.
    pub fn replace(&self, identity: &Identity) -> Result<(), TlsError> {
        self.config.set(config(identity.certified())?);
        Ok(())
    }

    /// Makes the handshake and returns the fingerprint of the server's certificate, whose key
    /// the server has proven to hold. A server that shows another certificate than the pinned
    /// one is `TlsError::OtherCertificate`, and the connection is closed before it got any data.
    ///
    /// Host names are not checked: a self-signed certificate names itself, so a matching name
    /// proves nothing, and a service stays the same one when its address changes. The
    /// fingerprint is what identifies it.
    ///
    /// There is no time limit in here: a server that stays silent keeps this waiting, so the
    /// caller sets one.
    pub async fn connect(
        &self,
        tcp: TcpStream,
        trust: &Trust,
    ) -> Result<(TlsStream, Fingerprint), TlsError> {
        let pinned = match trust {
            Trust::Pinned(expected) => Some(expected.clone()),
            Trust::FirstContact => None,
        };
        let check = Arc::new(ServerCheck::new(pinned));
        let mut config = ClientConfig::clone(&self.config.get());
        config.dangerous().set_certificate_verifier(check.clone());

        let connected = TlsConnector::from(Arc::new(config))
            .connect(unused_name(), tcp)
            .await;
        match (connected, check.shown(), trust) {
            (Ok(stream), Some(shown), _) => Ok((TlsStream::new(stream.into()), shown.clone())),
            (Ok(_), None, _) => Err(TlsError::Handshake {
                source: io::Error::other("the server showed no certificate"),
            }),
            (Err(_), Some(shown), Trust::Pinned(expected)) if shown != expected => {
                Err(TlsError::OtherCertificate {
                    expected: expected.clone(),
                    shown: shown.clone(),
                })
            }
            (Err(source), _, _) => Err(TlsError::Handshake { source }),
        }
    }
}

/// rustls wants a server name. It is neither checked nor, being an address, sent.
pub(crate) fn unused_name() -> ServerName<'static> {
    ServerName::from(Ipv4Addr::UNSPECIFIED)
}

/// The check in it is a stand-in: `connect` puts one of its own in for every connection.
pub(crate) fn config(certified: &Arc<CertifiedKey>) -> Result<ClientConfig, TlsError> {
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|problem| TlsError::Setup {
            said: problem.to_string(),
        })?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(ServerCheck::new(None)))
        .with_client_cert_resolver(Arc::new(SingleCertAndKey::from(Arc::clone(certified))));
    // A resumed session would skip the check of the server's certificate, and with it the pin.
    config.resumption = Resumption::disabled();
    // Without it the server does not ask for the certificate.
    config.alpn_protocols = vec![PEER_PROTOCOL.to_vec()];
    Ok(config)
}
