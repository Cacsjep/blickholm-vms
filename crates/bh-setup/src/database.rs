//! The database of the management server: there is one, the service has a user in it, and the
//! settings name both. What was written into the settings works at that moment, as with the route
//! `PUT /local/settings/database`: tried through `bh-db`, checked and saved through `bh-config`.

use bh_config::{Database, Settings};
use bh_db::{ConnectOptions, Db, DbError};
use bh_model::error::ApiError;
use bh_model::service::ServiceKind;
use tokio::runtime::{Builder, Runtime};

use crate::arguments::Place;
use crate::run::Report;
use crate::{error, folders, platform, sql};

pub(crate) const HOST: &str = "127.0.0.1";

const KIND: ServiceKind = ServiceKind::Management;

/// Tries connections.
pub(crate) struct Prober(Runtime);

impl Prober {
    fn new() -> Result<Self, ApiError> {
        Builder::new_current_thread()
            .enable_all()
            .build()
            .map(Self)
            .map_err(error::no_runtime)
    }

    /// It takes at most the 10 seconds of `bh-db`.
    pub(crate) fn reach(&self, database: &Database) -> Result<(), DbError> {
        let options = ConnectOptions {
            host: database.host.clone(),
            port: database.port,
            name: database.name.clone(),
            user: database.user.clone(),
            password: database.password.clone(),
        };
        self.0.block_on(Db::connect(options)).map(drop)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Keep,
    /// A new password for the user, and the settings with it.
    Renew,
}

/// `known` is our database as the settings name it, and what came of trying it; `port` is where
/// Postgres listens. A failure that a new password would not mend is returned.
fn next(known: Option<(&Database, Result<(), DbError>)>, port: u16) -> Result<Next, DbError> {
    match known {
        None => Ok(Next::Renew),
        Some((database, _)) if database.port != port => Ok(Next::Renew),
        Some((_, Ok(()))) => Ok(Next::Keep),
        Some((_, Err(DbError::WrongLogin { .. } | DbError::NoDatabase { .. }))) => Ok(Next::Renew),
        Some((_, Err(other))) => Err(other),
    }
}

/// Whether we made it. Any other connection was set by a person and is never touched.
fn is_ours(database: &Database) -> bool {
    database.host == HOST && database.name == sql::NAME && database.user == sql::NAME
}

pub(crate) fn prepare(place: &Place, report: &mut Report) -> Result<(), ApiError> {
    let places = bh_config::places(KIND);
    folders::ensure(&places, report)?;
    let mut settings = load()?;
    let prober = Prober::new()?;
    if let Some(known) = &settings.database {
        if !is_ours(known) {
            report.step(format!(
                "The settings name a database of your own at {}:{}: nothing is changed.",
                known.host, known.port
            ));
            return Ok(());
        }
        if prober.reach(known).is_ok() {
            report.step("The database is in order: nothing is changed.");
            return Ok(());
        }
    }
    let port = settings.database.as_ref().map(|known| known.port);
    let server = platform::start(place, &places, port, &prober, report)?;
    let known = settings
        .database
        .as_ref()
        .map(|known| (known, prober.reach(known)));
    if next(known, server.port).map_err(|why| why.api_error())? == Next::Keep {
        report.step("The database is in order: nothing is changed.");
        return Ok(());
    }
    let found = sql::look(&server)?;
    let password = bh_auth::new_token().map_err(|why| why.api_error())?;
    sql::create(&server, found, &password)?;
    report.step("The database and its user are in place.");
    let made = Database {
        host: HOST.to_owned(),
        port: server.port,
        name: sql::NAME.to_owned(),
        user: sql::NAME.to_owned(),
        password,
    };
    prober.reach(&made).map_err(|why| why.api_error())?;
    settings.database = Some(made);
    let file = &places.settings_file;
    bh_config::save(file, &settings).map_err(|why| why.api_error())?;
    platform::own(file)?;
    report.step("The connection is in the settings of the management server.");
    if bh_service::query(&bh_node::spec(KIND)) == bh_service::State::Running {
        report.step("The management server is running: restart it, so that it reads them.");
    }
    Ok(())
}

pub(crate) fn remove(place: &Place, report: &mut Report) -> Result<(), ApiError> {
    let places = bh_config::places(KIND);
    // Settings that cannot be read must not keep anybody from uninstalling.
    let known = load().ok().and_then(|settings| settings.database);
    let port = known.filter(is_ours).map(|known| known.port);
    platform::remove(place, &places, port, report)
}

fn load() -> Result<Settings, ApiError> {
    let file = bh_config::places(KIND).settings_file;
    bh_config::load(&file, KIND).map_err(|why| why.api_error())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ours() -> Database {
        Database {
            host: HOST.to_owned(),
            port: 54320,
            name: sql::NAME.to_owned(),
            user: sql::NAME.to_owned(),
            password: "pw".to_owned(),
        }
    }

    #[test]
    fn a_connection_that_works_is_kept() {
        let ours = ours();
        assert_eq!(next(Some((&ours, Ok(()))), 54320), Ok(Next::Keep));
    }

    #[test]
    fn a_connection_is_made_anew_when_that_mends_it() {
        let ours = ours();
        let login = || DbError::WrongLogin {
            user: "blickholm".to_owned(),
        };
        let gone = DbError::NoDatabase {
            name: "blickholm".to_owned(),
        };
        assert_eq!(next(None, 54320), Ok(Next::Renew));
        assert_eq!(next(Some((&ours, Err(login()))), 54320), Ok(Next::Renew));
        assert_eq!(next(Some((&ours, Err(gone))), 54320), Ok(Next::Renew));
        let other_port = next(Some((&ours, Err(DbError::TimedOut))), 54321);
        assert_eq!(other_port, Ok(Next::Renew));
    }

    #[test]
    fn another_failure_changes_no_password() {
        let ours = ours();
        let answer = next(Some((&ours, Err(DbError::TimedOut))), 54320);
        assert_eq!(answer, Err(DbError::TimedOut));
    }

    #[test]
    fn a_database_elsewhere_is_not_ours() {
        assert!(is_ours(&ours()));
        let mut other = ours();
        other.host = "db.example".to_owned();
        assert!(!is_ours(&other));
        let mut other = ours();
        other.name = "vms".to_owned();
        assert!(!is_ours(&other));
    }
}
