//! What can go wrong while a secret is made.

use std::fmt;

use bh_model::error::ApiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    /// The random source of the system failed, so nothing secret can be made.
    NoRandom,
}

impl AuthError {
    /// The code a page looks its text up by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoRandom => "auth.no_random",
        }
    }

    /// Code and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        ApiError::new(self.code(), self.to_string())
    }
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRandom => f.write_str(
                "The operating system gave no random numbers, so no secret could be made: try \
                 again, and restart this computer if it happens again.",
            ),
        }
    }
}

impl std::error::Error for AuthError {}

#[cfg(test)]
mod tests {
    use bh_model::error::is_code;

    use super::*;

    #[test]
    fn the_error_has_a_code_and_a_sentence() {
        let answer = AuthError::NoRandom.api_error();
        assert!(is_code(&answer.code), "{}", answer.code);
        assert!(answer.error.ends_with('.') && !answer.error.contains("  "));
    }
}
