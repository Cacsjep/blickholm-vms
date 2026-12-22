//! The two certificate checks of the handshake. They ask for no chain, name or date, because
//! trust here is the fingerprint. They do verify the signature of the handshake, so nobody passes
//! with a certificate whose key they do not hold.

use std::sync::{Arc, OnceLock};

use bh_model::fingerprint::Fingerprint;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{CertificateError, DigitallySignedStruct, DistinguishedName, Error, SignatureScheme};

use crate::info::fingerprint;

/// The cryptography of every connection, named here so that nothing depends on what another
/// crate installed as the default of the process.
// Deprecated only because ring has no post-quantum key exchange; ring is this product's choice.
#[allow(deprecated)]
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The client's look at the server, made anew for every connection.
#[derive(Debug)]
pub(crate) struct ServerCheck {
    pinned: Option<Fingerprint>,
    shown: OnceLock<Fingerprint>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCheck {
    /// Without `pinned` any certificate passes.
    pub(crate) fn new(pinned: Option<Fingerprint>) -> Self {
        Self {
            pinned,
            shown: OnceLock::new(),
            algorithms: provider().signature_verification_algorithms,
        }
    }

    /// What the server showed, once it has. Proven only when the handshake succeeded.
    pub(crate) fn shown(&self) -> Option<&Fingerprint> {
        self.shown.get()
    }
}

impl ServerCertVerifier for ServerCheck {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let shown = fingerprint(end_entity).map_err(|_| CertificateError::BadEncoding)?;
        let welcome = self.pinned.as_ref().is_none_or(|pinned| *pinned == shown);
        // Asked once per connection, so there is nothing to overwrite.
        let _ = self.shown.set(shown);
        if welcome {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// The server's look at another service: a certificate is asked for, not demanded, and any
/// passes. A browser never meets this check (`server.rs`).
#[derive(Debug)]
pub(crate) struct ClientCheck {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ClientCheck {
    pub(crate) fn new() -> Self {
        Self {
            algorithms: provider().signature_verification_algorithms,
        }
    }
}

impl ClientCertVerifier for ClientCheck {
    fn offer_client_auth(&self) -> bool {
        true
    }

    /// A caller without one has no fingerprint, and what needs one is refused above this crate.
    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}
