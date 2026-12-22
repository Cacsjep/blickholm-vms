//! What can go wrong, as code, values and a sentence that says what to do.

// Each system uses only some of them; together they are the list of our codes.
#![allow(dead_code)]

use std::fmt::Display;
use std::path::Path;

use bh_model::error::ApiError;

pub(crate) fn no_runtime(reason: impl Display) -> ApiError {
    because(
        "setup.no_runtime",
        format!("bh-setup could not start its work ({reason}): try again."),
        reason,
    )
}

pub(crate) fn program_not_started(program: &str, reason: impl Display) -> ApiError {
    let sentence = format!(
        "The program {program} could not be started ({reason}): check that it is installed, then \
         run the installer again."
    );
    because("setup.program_not_started", sentence, reason).with("program", program)
}

pub(crate) fn program_timed_out(program: &str, seconds: u64) -> ApiError {
    let sentence = format!(
        "The program {program} did not finish within {seconds} seconds and was ended: see the \
         log file setup.log, then run the installer again."
    );
    ApiError::new("setup.program_timed_out", sentence)
        .with("program", program)
        .with("seconds", seconds.to_string())
}

pub(crate) fn postgres_not_found(place: &str) -> ApiError {
    let sentence = format!(
        "Postgres was not found ({place}), so there is nowhere to keep the database: install it \
         again with the installer or the package manager."
    );
    ApiError::new("setup.postgres_not_found", sentence).with("place", place)
}

pub(crate) fn postgres_not_running() -> ApiError {
    ApiError::new(
        "setup.postgres_not_running",
        "The Postgres of this system does not run, so the database could not be set up: start it \
         with \"systemctl start postgresql\", then run the installation again.",
    )
}

pub(crate) fn port_none_free(first: u16, last: u16) -> ApiError {
    let sentence = format!(
        "No port from {first} to {last} is free, so Postgres has none to listen on: name a free \
         one with --port."
    );
    ApiError::new("setup.port_none_free", sentence)
        .with("first", first.to_string())
        .with("last", last.to_string())
}

pub(crate) fn port_taken(port: u16) -> ApiError {
    let sentence = format!(
        "The port {port} is used by another program or reserved by the system: name another one \
         with --port, or leave it out."
    );
    ApiError::new("setup.port_taken", sentence).with("port", port.to_string())
}

pub(crate) fn cluster_unusable(folder: &Path) -> ApiError {
    let sentence = format!(
        "The folder {} holds other files than a database of Postgres, so it is left alone: name \
         an empty folder with --cluster-dir.",
        folder.display()
    );
    ApiError::new("setup.cluster_unusable", sentence).with("path", folder.display().to_string())
}

pub(crate) fn cluster_missing(service: &str, folder: &Path) -> ApiError {
    let sentence = format!(
        "The service {service} is installed, but {} holds no database: name the folder in use \
         with --cluster-dir, or run \"bh-setup database remove\" to begin with an empty one.",
        folder.display()
    );
    ApiError::new("setup.cluster_missing", sentence)
        .with("service", service)
        .with("path", folder.display().to_string())
}

pub(crate) fn initdb_failed(reason: impl Display) -> ApiError {
    let sentence = format!(
        "Postgres could not make the files of its database ({reason}): check the free space on \
         the disk and the log file setup.log, then run the installer again."
    );
    because("setup.initdb_failed", sentence, reason)
}

/// `doing` is a word such as "started".
pub(crate) fn service_failed(service: &str, doing: &str, reason: impl Display) -> ApiError {
    let sentence = format!(
        "The Windows service {service} could not be {doing} ({reason}): look at it in the list \
         of services and in the event log, then run the installer again."
    );
    because("setup.service_failed", sentence, reason)
        .with("service", service)
        .with("doing", doing)
}

pub(crate) fn postgres_not_ready(port: u16, reason: impl Display) -> ApiError {
    let sentence = format!(
        "Postgres was started but accepts no connections on port {port} ({reason}): see the \
         folder log in the folder of the database, then run the installer again."
    );
    because("setup.postgres_not_ready", sentence, reason).with("port", port.to_string())
}

pub(crate) fn superuser_unknown(file: &Path) -> ApiError {
    let sentence = format!(
        "The connection to the database has to be made anew, but the file {} with the password \
         of Postgres is missing: put it back from a backup, or set a connection with \"bh-ctl \
         management database set\".",
        file.display()
    );
    ApiError::new("setup.superuser_unknown", sentence).with("path", file.display().to_string())
}

pub(crate) fn sql_failed(reason: impl Display) -> ApiError {
    let sentence = format!(
        "Postgres refused to set up or remove the database ({reason}): see the log file \
         setup.log, then run the installer again."
    );
    because("setup.sql_failed", sentence, reason)
}

/// `doing` is a word such as "written".
pub(crate) fn file_failed(path: &Path, doing: &str, reason: impl Display) -> ApiError {
    let sentence = format!(
        "{} could not be {doing} ({reason}): run this as administrator or root, close programs \
         that use it, and check the free space on the disk.",
        path.display()
    );
    because("setup.file_failed", sentence, reason)
        .with("path", path.display().to_string())
        .with("doing", doing)
}

pub(crate) fn protect_failed(path: &Path, reason: impl Display) -> ApiError {
    let sentence = format!(
        "The permissions of {} could not be set ({reason}), so its secrets would not be safe: \
         run this as administrator or root, after the account of the service was made.",
        path.display()
    );
    because("setup.protect_failed", sentence, reason).with("path", path.display().to_string())
}

fn because(code: &str, sentence: String, reason: impl Display) -> ApiError {
    ApiError::new(code, sentence).with("reason", reason.to_string())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bh_model::error::is_code;

    use super::*;

    #[test]
    fn every_error_has_a_code_and_a_sentence_of_its_own() {
        let path = Path::new("folder");
        let every = [
            no_runtime("x"),
            program_not_started("psql", "x"),
            program_timed_out("psql", 5),
            postgres_not_found("x"),
            postgres_not_running(),
            port_none_free(1, 2),
            port_taken(1),
            cluster_unusable(path),
            cluster_missing("s", path),
            initdb_failed("x"),
            service_failed("s", "started", "x"),
            postgres_not_ready(1, "x"),
            superuser_unknown(path),
            sql_failed("x"),
            file_failed(path, "written", "x"),
            protect_failed(path, "x"),
        ];
        let codes: BTreeSet<&str> = every.iter().map(|error| error.code.as_str()).collect();
        assert_eq!(codes.len(), every.len());
        for error in &every {
            assert!(is_code(&error.code), "{}", error.code);
            assert!(error.error.ends_with('.'), "{}", error.error);
            assert!(!error.error.contains("  "), "{}", error.error);
        }
    }
}
