//! Hashes of passwords as text: `pbkdf2-sha256$<iterations>$<salt hex>$<hash hex>`. The
//! iterations stand in it, so that they can grow later and older hashes still work.

use std::num::NonZeroU32;

use ring::digest::SHA256_OUTPUT_LEN;
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};

use crate::error::AuthError;
use crate::{random, to_hex};

const SCHEME: &str = "pbkdf2-sha256";
const ITERATIONS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
/// A stored form that asks for more would only keep a processor busy.
const MAX_ITERATIONS: u32 = 10_000_000;
const SALT_LEN: usize = 16;

type Hash = [u8; SHA256_OUTPUT_LEN];

/// The text to store for this password. Two calls never give the same one.
pub fn hash_password(password: &str) -> Result<String, AuthError> {
    Ok(stored_form(password, ITERATIONS, &random::<SALT_LEN>()?))
}

/// Whether this is the password the stored text was made from. A text that is not well formed
/// fits no password.
pub fn verify_password(password: &str, stored: &str) -> bool {
    let Some((iterations, salt, hash)) = parse(stored) else {
        return false;
    };
    pbkdf2::verify(
        PBKDF2_HMAC_SHA256,
        iterations,
        &salt,
        password.as_bytes(),
        &hash,
    )
    .is_ok()
}

fn stored_form(password: &str, iterations: NonZeroU32, salt: &[u8]) -> String {
    let hash = derive(password, iterations, salt);
    format!("{SCHEME}${iterations}${}${}", to_hex(salt), to_hex(&hash))
}

fn derive(password: &str, iterations: NonZeroU32, salt: &[u8]) -> Hash {
    let mut hash = [0; SHA256_OUTPUT_LEN];
    pbkdf2::derive(
        PBKDF2_HMAC_SHA256,
        iterations,
        salt,
        password.as_bytes(),
        &mut hash,
    );
    hash
}

fn parse(stored: &str) -> Option<(NonZeroU32, [u8; SALT_LEN], Hash)> {
    let mut parts = stored.split('$');
    let (scheme, iterations) = (parts.next()?, parts.next()?);
    let (salt, hash) = (parts.next()?, parts.next()?);
    let digits = iterations.bytes().all(|c| c.is_ascii_digit());
    if scheme != SCHEME || !digits || parts.next().is_some() {
        return None;
    }
    let iterations: NonZeroU32 = iterations.parse().ok()?;
    if iterations.get() > MAX_ITERATIONS {
        return None;
    }
    Some((iterations, from_hex(salt)?, from_hex(hash)?))
}

/// Exactly `N` bytes, or `None`.
fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits: Vec<u8> = text
        .chars()
        .map(|c| c.to_digit(16).and_then(|digit| u8::try_from(digit).ok()))
        .collect::<Option<_>>()?;
    let (pairs, rest) = digits.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let bytes: Vec<u8> = pairs.iter().map(|[high, low]| (high << 4) | low).collect();
    bytes.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEW: NonZeroU32 = NonZeroU32::new(2).unwrap();
    const SALT: [u8; SALT_LEN] = [7; SALT_LEN];

    #[test]
    fn a_password_fits_its_own_hash_only() {
        let stored = hash_password("Grüße aus Wien").unwrap();
        assert!(stored.starts_with("pbkdf2-sha256$600000$"), "{stored}");
        assert_eq!(stored.len(), "pbkdf2-sha256$600000$".len() + 32 + 1 + 64);
        assert!(verify_password("Grüße aus Wien", &stored));
        assert!(!verify_password("Grüße aus Graz", &stored));
    }

    #[test]
    fn the_iterations_are_read_from_the_stored_form() {
        let stored = stored_form("one password", FEW, &SALT);
        assert!(verify_password("one password", &stored));
        assert!(!verify_password("", &stored));
        let other = stored.replacen("$2$", "$3$", 1);
        assert!(!verify_password("one password", &other));
    }

    #[test]
    fn a_malformed_stored_form_fits_nothing() {
        let good = stored_form("one password", FEW, &SALT);
        assert!(parse(&good).is_some());
        let bad = [
            String::new(),
            "one password".to_owned(),
            good.replacen("sha256", "sha1", 1),
            good.replacen("$2$", "$0$", 1),
            good.replacen("$2$", "$+2$", 1),
            good.replacen("$2$", "$$", 1),
            good.replacen("$2$", "$10000001$", 1),
            good.replacen("$2$", "$99999999999$", 1),
            good.replacen("$0707", "$07", 1),
            good.replacen("$0707", "$070", 1),
            good.replacen("$0707", "$07x7", 1),
            format!("{good}00"),
            format!("{good}$"),
            good.rsplit_once('$').unwrap().0.to_owned(),
        ];
        for stored in bad {
            assert!(parse(&stored).is_none(), "{stored}");
            assert!(!verify_password("one password", &stored), "{stored}");
        }
    }

    /// The vectors of RFC 6070 with SHA-256 in place of SHA-1, as they are commonly published.
    #[test]
    fn the_hash_is_pbkdf2_with_sha256() {
        for (iterations, expected) in [
            (
                1,
                "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b",
            ),
            (
                4096,
                "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a",
            ),
        ] {
            let hash = derive("password", NonZeroU32::new(iterations).unwrap(), b"salt");
            assert_eq!(to_hex(&hash), expected, "{iterations}");
        }
    }
}
