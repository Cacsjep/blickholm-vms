//! The codes for what `bh-tls` refuses; the sentences are its own.

use bh_model::error::ApiError;
use bh_tls::TlsError;

pub(crate) fn tls_error(problem: &TlsError) -> ApiError {
    let answer = ApiError::new(code(problem), problem.to_string());
    values(problem, answer)
}

fn code(problem: &TlsError) -> &'static str {
    match problem {
        TlsError::File { .. } => "certificate.file_failed",
        TlsError::HalfPair { .. } => "certificate.half_pair",
        TlsError::Content { problem, .. } => code(problem),
        TlsError::TooLarge => "certificate.too_large",
        TlsError::NotACertificate => "certificate.not_a_certificate",
        TlsError::NotAKey => "certificate.not_a_key",
        TlsError::KeyHasPassword => "certificate.key_has_password",
        TlsError::KeyNotPkcs8 => "certificate.key_old_format",
        TlsError::WrongKey => "certificate.wrong_key",
        TlsError::KeyUnusable { .. } => "certificate.key_unusable",
        TlsError::NotYetValid { .. } => "certificate.not_yet_valid",
        TlsError::Expired { .. } => "certificate.expired",
        TlsError::BadPfx => "certificate.bad_pfx",
        TlsError::PfxWithoutPair => "certificate.pfx_without_key",
        TlsError::CannotMake { .. } => "certificate.cannot_make",
        TlsError::Setup { .. } => "certificate.setup_failed",
        TlsError::Handshake { .. } => "certificate.handshake_failed",
        TlsError::OtherCertificate { .. } => "certificate.other_certificate",
    }
}

fn values(problem: &TlsError, answer: ApiError) -> ApiError {
    match problem {
        TlsError::File { path, source, .. } => answer
            .with("path", path.display().to_string())
            .with("reason", source.to_string()),
        TlsError::HalfPair { there, missing } => answer
            .with("path", there.display().to_string())
            .with("missing", missing.display().to_string()),
        TlsError::Content { path, problem } => {
            values(problem, answer).with("path", path.display().to_string())
        }
        TlsError::KeyUnusable { said }
        | TlsError::CannotMake { said }
        | TlsError::Setup { said } => answer.with("reason", said),
        TlsError::NotYetValid { from } => answer.with("from", from),
        TlsError::Expired { until } => answer.with("until", until),
        TlsError::Handshake { source } => answer.with("reason", source.to_string()),
        TlsError::OtherCertificate { expected, shown } => answer
            .with("expected", expected.to_string())
            .with("shown", shown.to_string()),
        TlsError::TooLarge
        | TlsError::NotACertificate
        | TlsError::NotAKey
        | TlsError::KeyHasPassword
        | TlsError::KeyNotPkcs8
        | TlsError::WrongKey
        | TlsError::BadPfx
        | TlsError::PfxWithoutPair => answer,
    }
}

#[cfg(test)]
mod tests {
    use bh_model::error::is_code;

    use super::*;

    #[test]
    fn a_problem_in_a_file_keeps_its_code_and_names_the_file() {
        let inner = TlsError::KeyUnusable {
            said: "too short".to_owned(),
        };
        let expected = tls_error(&inner);
        let answer = tls_error(&TlsError::Content {
            path: "key".into(),
            problem: Box::new(inner),
        });
        assert!(is_code(&answer.code), "{}", answer.code);
        assert_eq!(answer.code, expected.code);
        assert_eq!(answer.values["reason"], "too short");
        assert_eq!(answer.values["path"], "key");
        assert!(answer.error.starts_with("key: "));
    }
}
