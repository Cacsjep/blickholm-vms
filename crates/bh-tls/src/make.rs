//! Makes the self-signed certificate a service starts with.

use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, KeyPair,
    KeyUsagePurpose, PKCS_ECDSA_P256_SHA256,
};
use rustls::pki_types::PrivatePkcs8KeyDer;
use x509_parser::time::ASN1Time;

use crate::error::TlsError;
use crate::identity::Pair;

/// The longest common name X.509 allows.
const LONGEST_COMMON_NAME: usize = 64;

/// A new ECDSA P-256 key with a certificate for `names` (DNS names and IP literals), valid
/// between two times in seconds since 1970.
pub(crate) fn self_signed(names: &[String], from: i64, until: i64) -> Result<Pair, TlsError> {
    let cannot = |said: rcgen::Error| TlsError::CannotMake {
        said: said.to_string(),
    };
    let bad_time = |_| TlsError::CannotMake {
        said: "its validity is out of range".to_owned(),
    };
    let mut params = CertificateParams::new(names.to_vec()).map_err(cannot)?;
    let common_name = names
        .iter()
        .find(|name| name.len() <= LONGEST_COMMON_NAME)
        .map_or("Blickholm VMS", String::as_str);
    let mut subject = DistinguishedName::new();
    subject.push(DnType::CommonName, common_name);
    params.distinguished_name = subject;
    // The same certificate is shown to clients and, by a connecting service, to servers.
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![
        ExtendedKeyUsagePurpose::ServerAuth,
        ExtendedKeyUsagePurpose::ClientAuth,
    ];
    params.not_before = ASN1Time::from_timestamp(from)
        .map_err(bad_time)?
        .to_datetime();
    params.not_after = ASN1Time::from_timestamp(until)
        .map_err(bad_time)?
        .to_datetime();

    // Named, because `KeyPair::generate` picks another curve.
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(cannot)?;
    let cert = params.self_signed(&key).map_err(cannot)?;
    Ok(Pair {
        chain: vec![cert.der().clone()],
        key: PrivatePkcs8KeyDer::from(key.serialize_der()),
    })
}
