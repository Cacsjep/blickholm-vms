//! The token a signed-in browser carries. The database knows only its hash, so nobody can sign
//! in with what is stored there.

use ring::digest::{SHA256, digest};

use crate::error::AuthError;
use crate::{random, to_hex};

/// 32 random bytes as 64 hex digits.
pub fn new_token() -> Result<String, AuthError> {
    Ok(to_hex(&random::<32>()?))
}

/// The SHA-256 of the token's text as 64 hex digits. A token is random enough that a slow hash
/// would add nothing.
pub fn token_hash(token: &str) -> String {
    to_hex(digest(&SHA256, token.as_bytes()).as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_differ_and_have_their_length() {
        let (one, other) = (new_token().unwrap(), new_token().unwrap());
        assert_ne!(one, other);
        assert_eq!(one.len(), 64);
        assert!(one.bytes().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn the_hash_is_sha256() {
        assert_eq!(
            token_hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
