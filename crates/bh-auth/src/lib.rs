//! The secrets of signing in: hashes of passwords and tokens of sessions. It may use `bh-model` and `ring`, and no network, file or database. Every piece of
//! cryptography is `ring`'s; here are only the text forms around it.
//!
//! [`hash_password`] and [`verify_password`] keep a processor busy for a good part of a second:
//! an async caller runs them on a blocking thread.

mod error;
mod password;
mod token;

pub use error::AuthError;
pub use password::{hash_password, verify_password};
pub use token::{new_token, token_hash};

use ring::rand::{SystemRandom, generate};

fn random<const N: usize>() -> Result<[u8; N], AuthError> {
    // `ring` does not say why it failed.
    generate(&SystemRandom::new())
        .map(|made| made.expose())
        .map_err(|_| AuthError::NoRandom)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
