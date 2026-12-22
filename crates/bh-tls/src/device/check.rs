//! The look at the certificate of a device.
//!
//! Chain, name and dates are not checked: no public authority vouches for a device, its
//! certificate names the factory or nothing, and its clock may be wrong. They would refuse good
//! devices and prove nothing. What does prove something is the fingerprint together with the
//! signature of the handshake: a certificate is public, so without the signature anybody could
//! show a copy of the remembered one.
//!
//! The signature is verified with the public key alone. The ready functions of rustls that take
//! the certificate also judge its form and refuse version 1, which some devices still have.

use std::sync::OnceLock;

use bh_model::fingerprint::Fingerprint;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature_with_raw_key};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, Error, PeerMisbehaved, SignatureScheme};
use x509_parser::asn1_rs::Any;
use x509_parser::prelude::{FromDer, X509Certificate};
use x509_parser::public_key::PublicKey;

use crate::verify::{ServerCheck, provider};

/// The shortest RSA key ring verifies.
const SHORTEST_RSA: usize = 2048;

/// Made anew for every connection.
#[derive(Debug)]
pub(super) struct DeviceCheck {
    certificate: ServerCheck,
    short_key: OnceLock<usize>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl DeviceCheck {
    /// Without `remembered` any certificate passes.
    pub(super) fn new(remembered: Option<Fingerprint>) -> Self {
        Self {
            certificate: ServerCheck::new(remembered),
            short_key: OnceLock::new(),
            algorithms: provider().signature_verification_algorithms,
        }
    }

    /// What the device showed, once it has. Proven only when the handshake succeeded.
    pub(super) fn shown(&self) -> Option<&Fingerprint> {
        self.certificate.shown()
    }

    /// The bits of the RSA key, when the signature was refused and the key is too short.
    pub(super) fn short_key(&self) -> Option<usize> {
        self.short_key.get().copied()
    }

    /// A short key fails like a wrong signature; this keeps the two apart for the reader.
    fn note_short_key(&self, cert: &X509Certificate<'_>) {
        if let Ok(PublicKey::RSA(key)) = cert.public_key().parsed() {
            let bits = key.key_size();
            if (1..SHORTEST_RSA).contains(&bits) {
                // Asked once per connection, so there is nothing to overwrite.
                let _ = self.short_key.set(bits);
            }
        }
    }
}

impl ServerCertVerifier for DeviceCheck {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.certificate.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        )
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let cert = parsed(cert)?;
        verify_tls12(message, &cert, dss, &self.algorithms)
            .inspect_err(|_| self.note_short_key(&cert))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let cert = parsed(cert)?;
        let key = SubjectPublicKeyInfoDer::from(cert.public_key().raw);
        verify_tls13_signature_with_raw_key(message, &key, dss, &self.algorithms)
            .inspect_err(|_| self.note_short_key(&cert))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

fn parsed<'a>(cert: &'a CertificateDer<'_>) -> Result<X509Certificate<'a>, Error> {
    let (_, cert) =
        X509Certificate::from_der(cert.as_ref()).map_err(|_| CertificateError::BadEncoding)?;
    Ok(cert)
}

/// rustls has a function for a bare key only for TLS 1.3. As there, the scheme must be one we
/// offered; in TLS 1.2 it does not name the curve, so every algorithm that fits the key is tried.
fn verify_tls12(
    message: &[u8],
    cert: &X509Certificate<'_>,
    dss: &DigitallySignedStruct,
    algorithms: &WebPkiSupportedAlgorithms,
) -> Result<HandshakeSignatureValid, Error> {
    let (_, candidates) = algorithms
        .mapping
        .iter()
        .find(|(scheme, _)| *scheme == dss.scheme)
        .ok_or(PeerMisbehaved::SignedHandshakeWithUnadvertisedSigScheme)?;
    let key = cert.public_key();
    let kind = key_kind(key.raw).ok_or(CertificateError::BadEncoding)?;
    let valid = candidates.iter().any(|algorithm| {
        *algorithm.public_key_alg_id() == *kind
            && algorithm
                .verify_signature(&key.subject_public_key.data, message, dss.signature())
                .is_ok()
    });
    if valid {
        Ok(HandshakeSignatureValid::assertion())
    } else {
        Err(CertificateError::BadSignature.into())
    }
}

/// The algorithm of a public key with its parameters: the content of the first field.
fn key_kind(key: &[u8]) -> Option<&[u8]> {
    let (_, fields) = Any::from_der(key).ok()?;
    let (_, kind) = Any::from_der(fields.data).ok()?;
    Some(kind.data)
}
