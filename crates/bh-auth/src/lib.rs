//! The secrets of signing in: hashes of passwords, tokens of sessions, and the sealing of
//! passwords that are needed again. It may use `bh-model` and `ring`, and no network or
//! database; the only file it touches is the key of [`SealKey`]. Every piece of cryptography is
//! `ring`'s; here are only the forms around it.
//!
//! [`hash_password`] and [`verify_password`] keep a processor busy for a good part of a second:
//! an async caller runs them on a blocking thread.

mod error;
mod password;
mod seal;
mod token;

pub use error::AuthError;
pub use password::{hash_password, verify_password};
pub use seal::{SealError, SealKey};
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
