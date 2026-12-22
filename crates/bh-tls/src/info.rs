//! What a certificate says about itself: the part a person is shown, and its validity.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::{SystemTime, UNIX_EPOCH};

use bh_model::fingerprint::Fingerprint;
use x509_parser::prelude::{FromDer, GeneralName, X509Certificate};
use x509_parser::time::ASN1Time;

use crate::error::TlsError;

/// What a person is shown of a certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertInfo {
    /// SHA-256 over the DER of the service's own certificate, the first of the chain.
    pub fingerprint: Fingerprint,
    pub subject: String,
    /// The DNS names and IP addresses it is made out for.
    pub names: Vec<String>,
    /// UTC, like "2026-12-22T14:03:07Z".
    pub not_before: String,
    pub not_after: String,
    /// Subject and issuer are the same name.
    pub self_signed: bool,
}

/// `CertInfo` with the validity as seconds since 1970, to compare with the clock.
pub(crate) struct Described {
    pub(crate) info: CertInfo,
    valid_from: i64,
    valid_until: i64,
}

impl Described {
    pub(crate) fn check_validity(&self, now: i64) -> Result<(), TlsError> {
        if now < self.valid_from {
            return Err(TlsError::NotYetValid {
                from: self.info.not_before.clone(),
            });
        }
        if now > self.valid_until {
            return Err(TlsError::Expired {
                until: self.info.not_after.clone(),
            });
        }
        Ok(())
    }
}

pub(crate) fn describe(der: &[u8]) -> Result<Described, TlsError> {
    let (rest, cert) = X509Certificate::from_der(der).map_err(|_| TlsError::NotACertificate)?;
    if !rest.is_empty() {
        return Err(TlsError::NotACertificate);
    }
    let mut names = Vec::new();
    if let Ok(Some(extension)) = cert.subject_alternative_name() {
        names.extend(extension.value.general_names.iter().filter_map(shown_name));
    }
    let valid_from = cert.validity().not_before.timestamp();
    let valid_until = cert.validity().not_after.timestamp();
    Ok(Described {
        info: CertInfo {
            fingerprint: fingerprint(der)?,
            subject: cert.subject().to_string(),
            names,
            not_before: utc_text(valid_from),
            not_after: utc_text(valid_until),
            self_signed: cert.subject().as_raw() == cert.issuer().as_raw(),
        },
        valid_from,
        valid_until,
    })
}

fn shown_name(name: &GeneralName<'_>) -> Option<String> {
    match name {
        GeneralName::DNSName(text) => Some((*text).to_owned()),
        GeneralName::IPAddress(bytes) => {
            if let Ok(v4) = <[u8; 4]>::try_from(*bytes) {
                Some(Ipv4Addr::from(v4).to_string())
            } else {
                let v6 = <[u8; 16]>::try_from(*bytes).ok()?;
                Some(Ipv6Addr::from(v6).to_string())
            }
        }
        _ => None,
    }
}

pub(crate) fn fingerprint(der: &[u8]) -> Result<Fingerprint, TlsError> {
    let digest = ring::digest::digest(&ring::digest::SHA256, der);
    let hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    // A SHA-256 always parses; the error is there so that nothing here can panic.
    Fingerprint::parse(&hex).map_err(|_| TlsError::NotACertificate)
}

/// Seconds since 1970 as "2026-12-22T14:03:07Z".
fn utc_text(seconds: i64) -> String {
    let Ok(time) = ASN1Time::from_timestamp(seconds) else {
        return "unknown".to_owned();
    };
    let time = time.to_datetime();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second()
    )
}

/// Seconds since 1970; a clock before 1970 counts as 1970.
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make;

    /// 2026-12-22T14:03:07Z.
    const NOON: i64 = 1_797_948_187;

    #[test]
    fn formats_times() {
        assert_eq!(utc_text(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_text(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_text(NOON), "2026-12-22T14:03:07Z");
        assert_eq!(utc_text(i64::MAX), "unknown");
    }

    #[test]
    fn tells_what_a_certificate_says() {
        let names = ["vms.example", "192.0.2.7", "2001:db8::7"].map(str::to_owned);
        let pair = make::self_signed(&names, NOON, NOON + 60).unwrap();
        let described = describe(&pair.chain[0]).unwrap();
        let info = &described.info;
        assert_eq!(info.names, names);
        assert_eq!(info.subject, "CN=vms.example");
        assert_eq!(info.not_before, "2026-12-22T14:03:07Z");
        assert_eq!(info.not_after, "2026-12-22T14:04:07Z");
        assert!(info.self_signed);
        assert_eq!(info.fingerprint, fingerprint(&pair.chain[0]).unwrap());

        assert!(described.check_validity(NOON).is_ok());
        assert!(described.check_validity(NOON + 60).is_ok());
        assert!(matches!(
            described.check_validity(NOON - 1),
            Err(TlsError::NotYetValid { .. })
        ));
        assert!(matches!(
            described.check_validity(NOON + 61),
            Err(TlsError::Expired { .. })
        ));
    }

    #[test]
    fn refuses_what_is_no_certificate() {
        assert!(describe(b"").is_err());
        assert!(describe(b"hello").is_err());
        let pair = make::self_signed(&["vms.example".to_owned()], NOON, NOON + 60).unwrap();
        let mut longer = pair.chain[0].to_vec();
        longer.push(0);
        assert!(describe(&longer).is_err());
    }
}
