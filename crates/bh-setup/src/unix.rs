//! What is different on Linux: a file has an owner and a mode, and Postgres is the one of the
//! system, whose superuser is the account `postgres`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::Duration;

use bh_config::Places;
use bh_model::error::ApiError;

use crate::arguments::Place;
use crate::child::Call;
use crate::clusters::{self, Refusal};
use crate::database::Prober;
use crate::error;
use crate::run::Report;
use crate::sql::{self, Server};

/// The account and the group of the services, which the package makes before it calls us. Whoever
/// is in the group may use the local channel (`bh-http`) and read the logs.
const OWNER: &str = "blickholm-vms:blickholm";
/// The service writes, its group reads, nobody else sees anything. Files with secrets have a
/// narrower mode of their own.
const MODE: u32 = 0o750;

const LIST: &str = "/usr/bin/pg_lsclusters";
const PSQL: &str = "/usr/bin/psql";
const DEFAULT_PORT: u16 = 5432;

const PROGRAM_WITHIN: Duration = Duration::from_secs(60);

/// Only the folders we made: the package and systemd see to those that were there.
pub(crate) fn protect(_: &[PathBuf], made: &[PathBuf]) -> Result<(), ApiError> {
    for folder in made {
        own(folder)?;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(MODE))
            .map_err(|reason| error::protect_failed(folder, reason))?;
    }
    Ok(())
}

/// Gives a file made by root to the service, which could not read it otherwise.
pub(crate) fn own(path: &Path) -> Result<(), ApiError> {
    Call::new("chown", PROGRAM_WITHIN)
        // A link is changed itself, not what it points to.
        .args(["--no-dereference", OWNER])
        .args([path])
        .checked(|reason| error::protect_failed(path, reason))
        .map(drop)
}

pub(crate) fn end(child: &mut Child) {
    let _ = child.kill();
}

/// Finds the Postgres that runs. `known` is the port in our settings.
pub(crate) fn start(
    place: &Place,
    _: &Places,
    known: Option<u16>,
    _: &Prober,
    report: &mut Report,
) -> Result<Server, ApiError> {
    let port = find(place.port.or(known))?.map_err(|refusal| match refusal {
        Refusal::NotFound => error::postgres_not_found("no cluster in pg_lsclusters fits"),
        Refusal::NotRunning => error::postgres_not_running(),
    })?;
    report.step(format!("The Postgres of this system is on port {port}."));
    Ok(server(port))
}

/// Drops our database and our user. Without a Postgres there is nothing left to remove.
pub(crate) fn remove(
    _: &Place,
    _: &Places,
    known: Option<u16>,
    report: &mut Report,
) -> Result<(), ApiError> {
    match find(known) {
        Ok(Ok(port)) => {
            sql::drop_all(&server(port))?;
            report.step("The database and its user are removed.");
            Ok(())
        }
        Ok(Err(Refusal::NotRunning)) => Err(error::postgres_not_running()),
        Ok(Err(Refusal::NotFound)) => {
            report.step("There is no Postgres here any more, so no database is left.");
            Ok(())
        }
        Err(why) => Err(why),
    }
}

/// The port of the Postgres to use. Debian and Ubuntu list theirs; without the list the wanted
/// port or the usual one is taken.
fn find(wanted: Option<u16>) -> Result<Result<u16, Refusal>, ApiError> {
    if Path::new(LIST).exists() {
        let list = Call::new(LIST, PROGRAM_WITHIN)
            .args(["-h"])
            .checked(|reason| error::program_not_started("pg_lsclusters", reason))?;
        return Ok(clusters::choose(&clusters::read(&list.text), wanted));
    }
    if Path::new(PSQL).exists() {
        return Ok(Ok(wanted.unwrap_or(DEFAULT_PORT)));
    }
    Ok(Err(Refusal::NotFound))
}

/// As the account `postgres` over the socket, which Postgres trusts without a password.
fn server(port: u16) -> Server {
    let psql = Call::new("runuser", PROGRAM_WITHIN).args(["-u", "postgres", "--", PSQL]);
    Server {
        port,
        psql: Ok(psql),
    }
}
