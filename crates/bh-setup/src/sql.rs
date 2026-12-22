//! What is asked of Postgres, through `psql`. Names are constants of ours; the password is the
//! only value, and it reaches `psql` through its input, never through an argument.

use bh_model::error::ApiError;

use crate::child::Call;
use crate::error;

/// Of the user and of the database.
pub(crate) const NAME: &str = "blickholm";

/// Postgres would write a refused statement, with the password in it, into its own log. `terse`
/// keeps psql from quoting it.
const BEFORE: &str = "\
\\set VERBOSITY terse
SET log_statement = 'none';
SET log_min_error_statement = 'panic';
SET log_min_duration_statement = -1;
SET standard_conforming_strings = on;
SET password_encryption = 'scram-sha-256';
";

/// A Postgres that runs, and how to speak to it as its superuser.
pub(crate) struct Server {
    pub(crate) port: u16,
    /// Why there is no way only matters when something has to be changed.
    pub(crate) psql: Result<Call, ApiError>,
}

/// What there is already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Found {
    role: bool,
    database: bool,
}

/// The arguments of every call of `psql`: no settings of a person, no question, the bare values,
/// and an end at the first error.
pub(crate) fn arguments(port: u16) -> Vec<String> {
    let port = port.to_string();
    let words = [
        "-X",
        "-q",
        "-A",
        "-t",
        "-w",
        "-v",
        "ON_ERROR_STOP=1",
        "-d",
        "postgres",
        "-p",
        &port,
    ];
    words.map(str::to_owned).to_vec()
}

pub(crate) fn look(server: &Server) -> Result<Found, ApiError> {
    let answer = run(
        server,
        &format!(
            "SELECT 'role' FROM pg_catalog.pg_roles WHERE rolname = '{NAME}';\n\
             SELECT 'database' FROM pg_catalog.pg_database WHERE datname = '{NAME}';\n"
        ),
        "",
    )?;
    Ok(found(&answer))
}

fn found(answer: &str) -> Found {
    let has = |word: &str| answer.lines().any(|line| line.trim() == word);
    Found {
        role: has("role"),
        database: has("database"),
    }
}

/// Makes what is missing and gives the user this password.
pub(crate) fn create(server: &Server, found: Found, password: &str) -> Result<(), ApiError> {
    run(server, &creation(found, password), password).map(drop)
}

fn creation(found: Found, password: &str) -> String {
    let verb = if found.role { "ALTER" } else { "CREATE" };
    let password = literal(password);
    let mut sql = format!("{verb} ROLE {NAME} WITH LOGIN PASSWORD {password};\n");
    if !found.database {
        // template0, because only it may be copied with another encoding and sort order.
        sql.push_str(&format!(
            "CREATE DATABASE {NAME} OWNER {NAME} TEMPLATE template0 ENCODING 'UTF8' \
             LC_COLLATE 'C' LC_CTYPE 'C';\n"
        ));
    }
    sql
}

fn run(server: &Server, sql: &str, password: &str) -> Result<String, ApiError> {
    let call = server.psql.clone()?;
    let output = call
        .args(arguments(server.port))
        .input(format!("{BEFORE}{sql}"))
        .secret(password)
        .checked(error::sql_failed)?;
    Ok(output.text)
}

/// A text in quotes. With `standard_conforming_strings` the quote is the only character with a
/// meaning inside.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Only the Postgres of a Linux system outlives us; on Windows its whole cluster is deleted.
#[cfg(any(unix, test))]
pub(crate) fn drop_all(server: &Server) -> Result<(), ApiError> {
    run(server, &removal(), "").map(drop)
}

#[cfg(any(unix, test))]
fn removal() -> String {
    format!("DROP DATABASE IF EXISTS {NAME};\nDROP ROLE IF EXISTS {NAME};\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_cannot_end_the_literal() {
        assert_eq!(literal("abc"), "'abc'");
        assert_eq!(literal("a'; DROP ROLE x; --"), "'a''; DROP ROLE x; --'");
        assert_eq!(literal(r"a\'"), r"'a\'''");
    }

    #[test]
    fn the_answer_says_what_is_there() {
        let (yes, no) = (true, false);
        for (answer, role, database) in [
            ("", no, no),
            ("role\n", yes, no),
            ("role\r\ndatabase\r\n", yes, yes),
            ("database\n", no, yes),
        ] {
            assert_eq!(found(answer), Found { role, database }, "{answer:?}");
        }
    }

    #[test]
    fn only_what_is_missing_is_created() {
        let sql = |role, database| creation(Found { role, database }, "pw");
        assert!(sql(false, false).starts_with("CREATE ROLE blickholm WITH LOGIN PASSWORD 'pw';"));
        assert!(sql(false, false).contains("\nCREATE DATABASE blickholm OWNER blickholm "));
        assert_eq!(
            sql(true, true),
            "ALTER ROLE blickholm WITH LOGIN PASSWORD 'pw';\n"
        );
        assert!(sql(true, false).contains("CREATE DATABASE"));
    }

    #[test]
    fn the_database_goes_before_its_owner() {
        let sql = removal();
        assert!(sql.find("DATABASE").unwrap() < sql.find("ROLE").unwrap());
    }

    #[test]
    fn without_a_way_to_the_superuser_the_reason_is_returned() {
        let server = Server {
            port: 1,
            psql: Err(error::postgres_not_running()),
        };
        assert_eq!(
            look(&server).unwrap_err().code,
            "setup.postgres_not_running"
        );
        assert!(drop_all(&server).is_err());
    }

    #[test]
    fn the_arguments_name_the_port_and_ask_nothing() {
        let arguments = arguments(54320);
        assert!(arguments.ends_with(&["-p".to_owned(), "54320".to_owned()]));
        assert!(arguments.contains(&"-w".to_owned()));
    }
}
