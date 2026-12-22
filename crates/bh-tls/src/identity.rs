//! A certificate with its key: read from PEM or PFX, checked to belong together, ready for use.

use std::fmt;
use std::sync::Arc;

use bh_model::fingerprint::Fingerprint;
use p12_keystore::{KeyStore, Pkcs12ImportPolicy};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::sign::CertifiedKey;

use crate::error::TlsError;
use crate::info::{CertInfo, Described, describe};
use crate::pem;
use crate::verify::provider;

/// The most bytes a certificate, key or PFX file may have.
pub(crate) const LARGEST_FILE: usize = 1024 * 1024;

/// The certificate chain and private key of this service. A clone is cheap.
#[derive(Clone)]
pub struct Identity {
    inner: Arc<Inner>,
}

struct Inner {
    certified: Arc<CertifiedKey>,
    described: Described,
}

impl Identity {
    pub fn info(&self) -> &CertInfo {
        &self.inner.described.info
    }

    pub fn fingerprint(&self) -> &Fingerprint {
        &self.info().fingerprint
    }

    pub(crate) fn certified(&self) -> &Arc<CertifiedKey> {
        &self.inner.certified
    }

    pub(crate) fn check_validity(&self, now: i64) -> Result<(), TlsError> {
        self.inner.described.check_validity(now)
    }
}

/// By hand, so that the key can never get into a log line.
impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("info", self.info())
            .finish_non_exhaustive()
    }
}

/// A chain, the service's own certificate first, and a key, not yet checked against each other.
/// Without `Debug`, because it holds the key.
pub(crate) struct Pair {
    pub(crate) chain: Vec<CertificateDer<'static>>,
    pub(crate) key: PrivatePkcs8KeyDer<'static>,
}

impl Pair {
    pub(crate) fn from_pfx(pfx: &[u8], password: &str) -> Result<Self, TlsError> {
        if pfx.len() > LARGEST_FILE {
            return Err(TlsError::TooLarge);
        }
        // Strict: only keys that come with their certificate.
        let store = KeyStore::from_pkcs12(pfx, password, Pkcs12ImportPolicy::Strict)
            .map_err(|_| TlsError::BadPfx)?;
        let (_, found) = store.private_key_chain().ok_or(TlsError::PfxWithoutPair)?;
        Ok(Self {
            chain: found
                .certs()
                .iter()
                .map(|cert| CertificateDer::from(cert.as_der().to_vec()))
                .collect(),
            key: PrivatePkcs8KeyDer::from(found.key().as_der().to_vec()),
        })
    }

    pub(crate) fn cert_pem(&self) -> String {
        self.chain
            .iter()
            .map(|cert| pem::section("CERTIFICATE", cert))
            .collect()
    }

    pub(crate) fn key_pem(&self) -> String {
        pem::section("PRIVATE KEY", self.key.secret_pkcs8_der())
    }

    /// Checks that the key belongs to the first certificate and that TLS can work with both.
    /// The validity is not looked at: an expired certificate still identifies a service.
    pub(crate) fn identity(&self) -> Result<Identity, TlsError> {
        let own = self.chain.first().ok_or(TlsError::NotACertificate)?;
        let described = describe(own)?;
        let key = PrivateKeyDer::Pkcs8(self.key.clone_key());
        let certified =
            CertifiedKey::from_der(self.chain.clone(), key, &provider()).map_err(|problem| {
                match problem {
                    rustls::Error::InconsistentKeys(_) => TlsError::WrongKey,
                    other => TlsError::KeyUnusable {
                        said: other.to_string(),
                    },
                }
            })?;
        Ok(Identity {
            inner: Arc::new(Inner {
                certified: Arc::new(certified),
                described,
            }),
        })
    }
}

pub(crate) fn chain_from_pem(text: &[u8]) -> Result<Vec<CertificateDer<'static>>, TlsError> {
    if text.len() > LARGEST_FILE {
        return Err(TlsError::TooLarge);
    }
    let chain = CertificateDer::pem_slice_iter(text)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| TlsError::NotACertificate)?;
    if chain.is_empty() {
        return Err(TlsError::NotACertificate);
    }
    Ok(chain)
}

pub(crate) fn key_from_pem(text: &[u8]) -> Result<PrivatePkcs8KeyDer<'static>, TlsError> {
    if text.len() > LARGEST_FILE {
        return Err(TlsError::TooLarge);
    }
    let word = b"ENCRYPTED";
    if text.windows(word.len()).any(|part| part == word) {
        return Err(TlsError::KeyHasPassword);
    }
    // The parser's own error quotes the line it stumbled over, which may be part of the key.
    match PrivateKeyDer::from_pem_slice(text).map_err(|_| TlsError::NotAKey)? {
        PrivateKeyDer::Pkcs8(key) => Ok(key),
        _ => Err(TlsError::KeyNotPkcs8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make;

    fn made() -> Pair {
        make::self_signed(&["vms.example".to_owned()], 0, 60).unwrap()
    }

    #[test]
    fn a_pair_survives_pem() {
        let pair = made();
        let chain = chain_from_pem(pair.cert_pem().as_bytes()).unwrap();
        let key = key_from_pem(pair.key_pem().as_bytes()).unwrap();
        assert_eq!(chain, pair.chain);
        assert_eq!(key, pair.key);
        assert!(pair.identity().is_ok());
    }

    #[test]
    fn the_first_certificate_must_be_the_one_of_the_key() {
        let (own, other) = (made(), made());
        let chained = |chain: Vec<CertificateDer<'static>>| Pair {
            chain,
            key: own.key.clone_key(),
        };
        let (first, second) = (own.chain[0].clone(), other.chain[0].clone());
        assert!(
            chained(vec![first.clone(), second.clone()])
                .identity()
                .is_ok()
        );
        assert!(matches!(
            chained(vec![second, first]).identity(),
            Err(TlsError::WrongKey)
        ));
        assert!(matches!(
            chained(vec![]).identity(),
            Err(TlsError::NotACertificate)
        ));
    }

    #[test]
    fn says_what_is_wrong_with_a_file() {
        let large = vec![b'x'; LARGEST_FILE + 1];
        assert!(matches!(chain_from_pem(&large), Err(TlsError::TooLarge)));
        assert!(matches!(key_from_pem(&large), Err(TlsError::TooLarge)));
        assert!(matches!(
            Pair::from_pfx(&large, ""),
            Err(TlsError::TooLarge)
        ));
        for text in ["", "hello", "-----BEGIN CERTIFICATE-----\nAAAA\n"] {
            assert!(matches!(
                chain_from_pem(text.as_bytes()),
                Err(TlsError::NotACertificate)
            ));
        }
        assert!(matches!(key_from_pem(b"hello"), Err(TlsError::NotAKey)));
        assert!(matches!(
            key_from_pem(pem::section("ENCRYPTED PRIVATE KEY", b"abc").as_bytes()),
            Err(TlsError::KeyHasPassword)
        ));
        for label in ["RSA PRIVATE KEY", "EC PRIVATE KEY"] {
            assert!(matches!(
                key_from_pem(pem::section(label, b"abc").as_bytes()),
                Err(TlsError::KeyNotPkcs8)
            ));
        }
        assert!(matches!(
            Pair::from_pfx(b"hello", ""),
            Err(TlsError::BadPfx)
        ));
    }

    #[test]
    fn debug_output_shows_no_key() {
        let shown = format!("{:?}", made().identity().unwrap());
        assert!(shown.contains("vms.example"));
        assert!(!shown.to_lowercase().contains("key"), "{shown}");
    }
}
