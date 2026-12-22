//! `cargo xtask test-db`: the tests that need Postgres.

use std::ffi::OsStr;
use std::path::Path;
use std::process::ExitCode;

use crate::cargo;

const VARIABLE: &str = "BH_TEST_DB";

pub fn run(root: &Path) -> Result<ExitCode, String> {
    if !is_given(std::env::var_os(VARIABLE).as_deref()) {
        return Err(format!(
            "The environment variable {VARIABLE} must hold the address of a Postgres made for \
             tests, because the tests write to it."
        ));
    }
    let args = [
        "test",
        "-p",
        "bh-db",
        "-p",
        "bh-management",
        "--locked",
        "--",
        "--ignored",
    ];
    let status = cargo::command(root, &args)
        .status()
        .map_err(|error| cargo::not_started("cargo test -p bh-db -p bh-management", &error))?;
    Ok(exit_code(status.code()))
}

fn is_given(address: Option<&OsStr>) -> bool {
    address.is_some_and(|address| !address.is_empty())
}

/// The code of the program as ours. A code that does not fit, or none at all, is a failure.
fn exit_code(code: Option<i32>) -> ExitCode {
    code.and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::is_given;

    #[test]
    fn an_empty_address_is_none() {
        assert!(!is_given(None));
        assert!(!is_given(Some(OsStr::new(""))));
        assert!(is_given(Some(OsStr::new("postgres://192.0.2.1/test"))));
    }
}
