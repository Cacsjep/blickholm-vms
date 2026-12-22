//! What can go wrong with the database, as sentences for a person. No variant carries the
//! password, and what Postgres said is taken without its details, which quote stored values.

use std::error::Error as _;
use std::fmt;

use bh_model::error::ApiError;
use tokio_postgres::error::SqlState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbError {
    Unreachable {
        host: String,
        port: u16,
        said: String,
    },
    /// Postgres does not say which of the two is wrong.
    WrongLogin {
        user: String,
    },
    NoDatabase {
        name: String,
    },
    TimedOut,
    /// The connection ended while a query ran, and the second try ended the same way.
    ConnectionLost {
        said: String,
    },
    /// A newer version of the program has been here.
    SchemaNewer {
        found: i32,
        known: i32,
    },
    /// `bh-model` refuses what is stored; `said` is its whole sentence.
    BadValue {
        entry: String,
        said: String,
    },
    /// `rule` is the name of the constraint in the database.
    Duplicate {
        rule: String,
    },
    /// Something another entry needs would be removed, or something is named that does not
    /// exist. `rule` is the name of the constraint in the database.
    BrokenLink {
        rule: String,
    },
    Other {
        said: String,
    },
}

impl DbError {
    /// Why no connection could be opened to `host` and `port` for `user` and the database `name`.
    pub(crate) fn from_connect(
        error: &tokio_postgres::Error,
        (host, port): (&str, u16),
        user: &str,
        name: &str,
    ) -> Self {
        let code = error.code();
        if is_wrong_login(code) {
            return Self::WrongLogin {
                user: user.to_owned(),
            };
        }
        if code == Some(&SqlState::INVALID_CATALOG_NAME) {
            return Self::NoDatabase {
                name: name.to_owned(),
            };
        }
        Self::Unreachable {
            host: host.to_owned(),
            port,
            said: said(error),
        }
    }

    pub(crate) fn from_query(error: &tokio_postgres::Error) -> Self {
        let code = error.code();
        if error.is_closed() || is_shutdown(code) || is_io(error) {
            return Self::ConnectionLost { said: said(error) };
        }
        // The server's own limit, which is set to the same time as ours.
        if code == Some(&SqlState::QUERY_CANCELED) {
            return Self::TimedOut;
        }
        let rule = || {
            let rule = error.as_db_error().and_then(|error| error.constraint());
            rule.unwrap_or("not known").to_owned()
        };
        if code == Some(&SqlState::UNIQUE_VIOLATION) {
            return Self::Duplicate { rule: rule() };
        }
        if code == Some(&SqlState::FOREIGN_KEY_VIOLATION) {
            return Self::BrokenLink { rule: rule() };
        }
        Self::Other { said: said(error) }
    }

    /// A row `bh-model` refuses. The start of its id is enough to recognise it.
    pub(crate) fn bad_value(entry: &str, id: &str, said: &str) -> Self {
        let id: String = id.chars().take(100).collect();
        Self::BadValue {
            entry: format!("{entry} {id:?}"),
            said: said.to_owned(),
        }
    }

    /// The code a page looks its text up by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unreachable { .. } => "database.unreachable",
            Self::WrongLogin { .. } => "database.wrong_login",
            Self::NoDatabase { .. } => "database.not_found",
            Self::TimedOut => "database.timed_out",
            Self::ConnectionLost { .. } => "database.connection_lost",
            Self::SchemaNewer { .. } => "database.schema_newer",
            Self::BadValue { .. } => "database.bad_value",
            Self::Duplicate { .. } => "database.duplicate",
            Self::BrokenLink { .. } => "database.broken_link",
            Self::Other { .. } => "database.failed",
        }
    }

    /// Code, values and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::Unreachable { host, port, said } => answer
                .with("host", host)
                .with("port", port.to_string())
                .with("reason", said),
            Self::WrongLogin { user } => answer.with("user", user),
            Self::NoDatabase { name } => answer.with("name", name),
            Self::TimedOut => answer,
            Self::ConnectionLost { said } | Self::Other { said } => answer.with("reason", said),
            Self::SchemaNewer { found, known } => answer
                .with("found", found.to_string())
                .with("known", known.to_string()),
            Self::BadValue { entry, said } => answer.with("entry", entry).with("reason", said),
            Self::Duplicate { rule } | Self::BrokenLink { rule } => answer.with("rule", rule),
        }
    }
}

fn is_wrong_login(code: Option<&SqlState>) -> bool {
    code == Some(&SqlState::INVALID_PASSWORD)
        || code == Some(&SqlState::INVALID_AUTHORIZATION_SPECIFICATION)
}

/// The server ends the connection after an answer with one of these codes.
fn is_shutdown(code: Option<&SqlState>) -> bool {
    code == Some(&SqlState::ADMIN_SHUTDOWN) || code == Some(&SqlState::CRASH_SHUTDOWN)
}

fn is_io(error: &tokio_postgres::Error) -> bool {
    error
        .source()
        .is_some_and(|source| source.is::<std::io::Error>())
}

/// What Postgres or the network said, on one line and without secrets.
pub(crate) fn said(error: &tokio_postgres::Error) -> String {
    let text = match (error.as_db_error(), error.source()) {
        (Some(answer), _) => answer.message().to_owned(),
        (None, Some(source)) => format!("{error}: {source}"),
        (None, None) => error.to_string(),
    };
    bh_log::scrub(&text)
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { host, port, said } => write!(
                f,
                "The database at {host}:{port} cannot be reached ({said}): check that Postgres is running. If it is, run the repair of the installer, or as an expert enter the connection on the command line with “bh-ctl management database”.",
            ),
            Self::WrongLogin { user } => write!(
                f,
                "The database refused the user “{user}”: run the repair of the installer, or as an expert enter the connection on the command line with “bh-ctl management database”.",
            ),
            Self::NoDatabase { name } => write!(
                f,
                "The database “{name}” does not exist: run the repair of the installer, or as an expert enter the connection on the command line with “bh-ctl management database”.",
            ),
            Self::TimedOut => f.write_str(
                "The database did not answer in time: try again, and check the load and the disk of its computer if it happens often.",
            ),
            Self::ConnectionLost { said } => write!(
                f,
                "The connection to the database was lost ({said}): check that Postgres is running, then try again.",
            ),
            Self::SchemaNewer { found, known } => write!(
                f,
                "The database was set up by a newer version of Blickholm VMS (it has schema {found}, this program knows up to {known}): install the newer version again.",
            ),
            Self::BadValue { entry, said } => {
                write!(f, "The database holds a value that is not valid in {entry}. {said}")
            }
            Self::Duplicate { rule } => write!(
                f,
                "Another entry in the database already holds a value that may be there only once ({rule}): remove that entry first.",
            ),
            Self::BrokenLink { rule } => write!(
                f,
                "Something here is still used by another entry, or belongs to one that is gone ({rule}): load the page again, and remove first what still belongs to it.",
            ),
            Self::Other { said } => write!(
                f,
                "The database could not do what was asked ({said}): the log of Postgres says more.",
            ),
        }
    }
}

impl std::error::Error for DbError {}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bh_model::error::is_code;

    use super::*;

    fn every_error() -> Vec<DbError> {
        let said = || "connection closed".to_owned();
        vec![
            DbError::Unreachable {
                host: "192.0.2.1".to_owned(),
                port: 5432,
                said: said(),
            },
            DbError::WrongLogin {
                user: "vms".to_owned(),
            },
            DbError::NoDatabase {
                name: "vms".to_owned(),
            },
            DbError::TimedOut,
            DbError::ConnectionLost { said: said() },
            DbError::SchemaNewer { found: 3, known: 2 },
            DbError::BadValue {
                entry: "the server 1".to_owned(),
                said: "\"x\" is not a state: it must be pending.".to_owned(),
            },
            DbError::Duplicate {
                rule: "once".to_owned(),
            },
            DbError::BrokenLink {
                rule: "link".to_owned(),
            },
            DbError::Other { said: said() },
        ]
    }

    #[test]
    fn every_error_is_a_plain_sentence() {
        for error in every_error() {
            let text = error.to_string();
            assert!(text.ends_with('.'), "{text}");
            assert!(text.contains(": "), "no word on what to do: {text}");
            assert!(!text.contains("  ") && !text.contains('\n'), "{text}");
        }
    }

    #[test]
    fn every_error_has_a_code_of_its_own() {
        let codes: BTreeSet<&str> = every_error().iter().map(DbError::code).collect();
        assert_eq!(codes.len(), every_error().len());
        for code in codes {
            assert!(is_code(code), "{code}");
        }
    }

    #[test]
    fn api_error_keeps_the_cause() {
        let answer = every_error()[0].api_error();
        assert_eq!(answer.code, "database.unreachable");
        assert_eq!(answer.values["host"], "192.0.2.1");
        assert_eq!(answer.values["port"], "5432");
        assert_eq!(answer.values["reason"], "connection closed");
    }

    #[test]
    fn codes_are_told_apart() {
        assert!(is_wrong_login(Some(&SqlState::from_code("28P01"))));
        assert!(is_wrong_login(Some(&SqlState::from_code("28000"))));
        assert!(!is_wrong_login(Some(&SqlState::from_code("3D000"))));
        assert!(!is_wrong_login(None));
        assert!(is_shutdown(Some(&SqlState::from_code("57P01"))));
        assert!(is_shutdown(Some(&SqlState::from_code("57P02"))));
        assert!(!is_shutdown(Some(&SqlState::from_code("57014"))));
        assert!(!is_shutdown(None));
    }
}
