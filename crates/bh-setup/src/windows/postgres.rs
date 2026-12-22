//! The Postgres the installer brings: its files are made once, it runs as a service of its own
//! with an account that may do little, and it is taken away with all of its data.
//!
//! The password of its superuser is kept in a file beside the settings of the management server,
//! in the folder only administrators and the service can read: without it an installation that
//! was cut off could not be finished, and a lost connection not be made again.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bh_config::{Database, Places};
use bh_db::DbError;
use bh_model::error::ApiError;
use bh_service::{Spec, State};

use super::{SYSTEM, allow_only, delete, icacls, read, system_program, write};
use crate::arguments::Place;
use crate::child::Call;
use crate::cluster::{self, Content};
use crate::database::{HOST, Prober};
use crate::error;
use crate::folders::{make, patiently, remove_tree};
use crate::run::Report;
use crate::sql::Server;

const SERVICE: Spec = Spec {
    name: "blickholm-vms-postgres",
    display: "Blickholm VMS Postgres",
};
/// The account of the service: it has no rights beyond a user's, and no password.
const ACCOUNT: &str = r"NT AUTHORITY\NetworkService";
const ACCOUNT_SID: &str = "*S-1-5-20";
const SUPERUSER: &str = "postgres";
const SUPERUSER_FILE: &str = "postgres-superuser";

/// ERROR_SERVICE_ALREADY_RUNNING, the exit code of `sc start`.
const ALREADY_RUNNING: i32 = 1056;

const INITDB_WITHIN: Duration = Duration::from_secs(600);
const PROGRAM_WITHIN: Duration = Duration::from_secs(60);
/// After a power failure Postgres first repairs its files.
const READY_WITHIN: Duration = Duration::from_secs(180);
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// Makes what is missing, starts it, and returns when it answers.
pub(crate) fn start(
    place: &Place,
    places: &Places,
    _: Option<u16>,
    prober: &Prober,
    report: &mut Report,
) -> Result<Server, ApiError> {
    let programs = programs(place)?;
    let cluster = cluster_folder(place, places);
    match content(&cluster)? {
        Content::Cluster => {}
        Content::Other => return Err(error::cluster_unusable(&cluster)),
        Content::Nothing => {
            if bh_service::query(&SERVICE) != State::NotInstalled {
                return Err(error::cluster_missing(SERVICE.name, &cluster));
            }
            let port = free_port(place.port)?;
            create(&programs, &cluster, places, port)?;
            report.step(format!(
                "The files of Postgres are made in {}, for the port {port}.",
                cluster.display()
            ));
        }
    }
    let conf = cluster.join("postgresql.conf");
    let port = cluster::port_in(&read(&conf)?)
        .ok_or_else(|| error::file_failed(&conf, "understood", "it names no port"))?;
    run_service(&programs, &cluster, port)?;
    let superuser = places.data_folder.join(SUPERUSER_FILE);
    let password = match fs::read_to_string(&superuser) {
        Ok(text) => Some(text.trim().to_owned()),
        Err(reason) if reason.kind() == io::ErrorKind::NotFound => None,
        Err(reason) => return Err(error::file_failed(&superuser, "read", reason)),
    };
    wait_until_ready(prober, port, password.clone().unwrap_or_default())?;
    report.step(format!("Postgres runs and answers on port {port}."));
    let psql = password
        .map(|password| {
            Call::new(programs.join("psql.exe"), PROGRAM_WITHIN)
                .args(["-h", HOST, "-U", SUPERUSER])
                .secret_env("PGPASSWORD", &password)
        })
        .ok_or_else(|| error::superuser_unknown(&superuser));
    Ok(Server { port, psql })
}

/// Takes the service away and deletes its data. What is not there is passed over.
pub(crate) fn remove(
    place: &Place,
    places: &Places,
    _: Option<u16>,
    report: &mut Report,
) -> Result<(), ApiError> {
    let cluster = cluster_folder(place, places);
    if content(&cluster)? == Content::Other {
        return Err(error::cluster_unusable(&cluster));
    }
    if bh_service::query(&SERVICE) != State::NotInstalled {
        stop_service()?;
        service_control(&["delete", SERVICE.name], "removed", &[0])?;
        report.step(format!("The service {} is removed.", SERVICE.name));
    }
    remove_tree(&cluster::unfinished(&cluster))?;
    remove_tree(&cluster)?;
    delete(&places.data_folder.join(SUPERUSER_FILE))?;
    if let Some(above) = cluster.parent() {
        // It fails when something else lies there, and that is right.
        let _ = fs::remove_dir(above);
    }
    report.step("The database is removed.");
    Ok(())
}

/// The folder with `initdb.exe`: `bin` in the folder of Postgres, or that folder itself.
fn programs(place: &Place) -> Result<PathBuf, ApiError> {
    let folder = place.postgres_dir.clone().unwrap_or_else(|| {
        let program = std::env::current_exe().unwrap_or_default();
        program.with_file_name("postgres")
    });
    [folder.join("bin"), folder.clone()]
        .into_iter()
        .find(|programs| programs.join("initdb.exe").is_file())
        .ok_or_else(|| error::postgres_not_found(&folder.display().to_string()))
}

/// Without a word from the installer it is `postgres` beside the folder of the management server.
fn cluster_folder(place: &Place, places: &Places) -> PathBuf {
    place.cluster_dir.clone().unwrap_or_else(|| {
        let service = places.settings_file.parent().unwrap_or(Path::new(""));
        service.with_file_name("postgres")
    })
}

fn content(folder: &Path) -> Result<Content, ApiError> {
    let names = fs::read_dir(folder)
        .and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
                .collect::<io::Result<Vec<String>>>()
        })
        .or_else(|reason| match reason.kind() {
            io::ErrorKind::NotFound => Ok(Vec::new()),
            _ => Err(error::file_failed(folder, "read", reason)),
        })?;
    Ok(cluster::content(&names))
}

fn free_port(wanted: Option<u16>) -> Result<u16, ApiError> {
    // Windows lets a program listen on one address while another listens on all of them, so
    // both are tried.
    let is_free = |port: u16| {
        [Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED]
            .into_iter()
            .all(|address| TcpListener::bind((address, port)).is_ok())
    };
    cluster::choose_port(wanted, is_free).map_err(|taken| match taken {
        Some(port) => error::port_taken(port),
        None => error::port_none_free(cluster::FIRST_PORT, cluster::LAST_PORT),
    })
}

/// Makes the cluster beside its folder and moves it there when it is whole, so that a run that
/// was cut off leaves nothing that looks like a database.
fn create(programs: &Path, cluster: &Path, places: &Places, port: u16) -> Result<(), ApiError> {
    let new = cluster::unfinished(cluster);
    remove_tree(&new)?;
    make(&new)?;
    // initdb puts the rights of an administrator down before it works. What is left is the
    // account itself, which needs a right of its own for that time. SYSTEM has one already.
    let me = own_sid()?;
    let guest = (me != SYSTEM).then(|| format!("*{me}"));
    let mut rights = vec![format!("{ACCOUNT_SID}:(OI)(CI)M")];
    rights.extend(guest.iter().map(|sid| format!("{sid}:(OI)(CI)F")));
    allow_only(&new, &rights)?;

    let password = bh_auth::new_token().map_err(|why| why.api_error())?;
    // Kept before the cluster exists, so that there is never a cluster without it.
    write(&places.data_folder.join(SUPERUSER_FILE), &password)?;
    let once = places.data_folder.join("initdb-password");
    let made = write(&once, &password)
        .and_then(|()| match &guest {
            Some(sid) => icacls(&once, &["/grant".to_owned(), format!("{sid}:R")]),
            None => Ok(()),
        })
        .and_then(|()| initdb(programs, &new, &once));
    // Whatever came of it, the file goes.
    let deleted = delete(&once);
    made.and(deleted)?;

    write(&new.join("pg_hba.conf"), cluster::HBA)?;
    let conf = new.join("postgresql.conf");
    let whole = read(&conf)? + &cluster::conf_lines(port);
    write(&conf, &whole)?;
    if let Some(sid) = guest {
        icacls(&new, &["/remove:g".to_owned(), sid])?;
    }
    // An empty folder may be there; one with something in it would have been refused before.
    let _ = fs::remove_dir(cluster);
    patiently(|| fs::rename(&new, cluster))
        .map_err(|reason| error::file_failed(cluster, "made", reason))
}

fn initdb(programs: &Path, folder: &Path, password: &Path) -> Result<(), ApiError> {
    let mut password_file = OsString::from("--pwfile=");
    password_file.push(password);
    Call::new(programs.join("initdb.exe"), INITDB_WITHIN)
        .args(["-U", SUPERUSER, "-A", "scram-sha-256"])
        .args(["-E", "UTF8", "--locale=C"])
        .args([password_file, OsString::from("-D"), folder.into()])
        .checked(error::initdb_failed)
        .map(drop)
}

fn own_sid() -> Result<String, ApiError> {
    let answer = Call::new(system_program("whoami.exe"), PROGRAM_WITHIN)
        .args(["/user", "/fo", "csv", "/nh"])
        .checked(|reason| error::program_not_started("whoami", reason))?;
    cluster::sid_in(&answer.text)
        .map(str::to_owned)
        .ok_or_else(|| error::program_not_started("whoami", "its answer was not understood"))
}

/// Registers the service when it is missing and starts it when it does not run.
fn run_service(programs: &Path, cluster: &Path, port: u16) -> Result<(), ApiError> {
    if bh_service::query(&SERVICE) == State::NotInstalled {
        Call::new(programs.join("pg_ctl.exe"), PROGRAM_WITHIN)
            .args(["register", "-N", SERVICE.name, "-U", ACCOUNT, "-S", "auto"])
            .args([OsString::from("-D"), cluster.into()])
            .checked(|reason| error::service_failed(SERVICE.name, "registered", reason))?;
    }
    if settled() == State::Running {
        return Ok(());
    }
    service_control(&["start", SERVICE.name], "started", &[0, ALREADY_RUNNING])?;
    match settled() {
        State::Running => Ok(()),
        _ => Err(error::postgres_not_ready(port, "its service ended again")),
    }
}

fn stop_service() -> Result<(), ApiError> {
    if settled() == State::Stopped {
        return Ok(());
    }
    service_control(&["stop", SERVICE.name], "stopped", &[0])?;
    match settled() {
        State::Stopped => Ok(()),
        _ => {
            let reason = "it did not end in time";
            Err(error::service_failed(SERVICE.name, "stopped", reason))
        }
    }
}

/// How the service is when it no longer starts or stops, or when the time for that is over.
fn settled() -> State {
    let start = Instant::now();
    loop {
        let state = bh_service::query(&SERVICE);
        let moves = matches!(state, State::Starting | State::Stopping);
        if !moves || start.elapsed() > READY_WITHIN {
            return state;
        }
        thread::sleep(LOOK_EVERY);
    }
}

/// `sc.exe` gives the error of Windows as its exit code.
fn service_control(words: &[&str], doing: &str, good: &[i32]) -> Result<(), ApiError> {
    let output = Call::new(system_program("sc.exe"), PROGRAM_WITHIN)
        .args(words.iter().copied())
        .run()?;
    if output.code.is_some_and(|code| good.contains(&code)) {
        return Ok(());
    }
    Err(error::service_failed(SERVICE.name, doing, output.reason()))
}

/// An answer is enough, also one that refuses the password.
fn wait_until_ready(prober: &Prober, port: u16, password: String) -> Result<(), ApiError> {
    let database = Database {
        host: HOST.to_owned(),
        port,
        name: SUPERUSER.to_owned(),
        user: SUPERUSER.to_owned(),
        password,
    };
    let start = Instant::now();
    loop {
        let why = match prober.reach(&database) {
            Ok(()) | Err(DbError::WrongLogin { .. } | DbError::NoDatabase { .. }) => return Ok(()),
            Err(DbError::Unreachable { said, .. }) => said,
            Err(other) => other.to_string(),
        };
        if start.elapsed() > READY_WITHIN {
            return Err(error::postgres_not_ready(port, why));
        }
        if bh_service::query(&SERVICE) == State::Stopped {
            return Err(error::postgres_not_ready(port, "its service ended again"));
        }
        thread::sleep(LOOK_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use bh_node::testing::Folder;

    use super::*;

    #[test]
    fn a_port_in_use_is_not_free() {
        let holder = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = holder.local_addr().unwrap().port();
        assert_eq!(free_port(Some(port)).unwrap_err().code, "setup.port_taken");
        let holder = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = holder.local_addr().unwrap().port();
        assert_eq!(free_port(Some(port)).unwrap_err().code, "setup.port_taken");
    }

    #[test]
    fn the_programs_are_found_with_and_without_bin() {
        let folder = Folder::new();
        let place = Place {
            postgres_dir: Some(folder.0.clone()),
            ..Place::default()
        };
        let missing = programs(&place).unwrap_err();
        assert_eq!(missing.code, "setup.postgres_not_found");
        fs::write(folder.0.join("initdb.exe"), "").unwrap();
        assert_eq!(programs(&place).unwrap(), folder.0);
        make(&folder.0.join("bin")).unwrap();
        fs::write(folder.0.join("bin").join("initdb.exe"), "").unwrap();
        assert_eq!(programs(&place).unwrap(), folder.0.join("bin"));
    }

    #[test]
    fn the_cluster_lies_beside_the_service() {
        let folder = Folder::new();
        let mut places = folder.places();
        places.settings_file = folder.0.join("management").join("settings.json");
        let cluster = cluster_folder(&Place::default(), &places);
        assert_eq!(cluster, folder.0.join("postgres"));
        assert_eq!(content(&cluster).unwrap(), Content::Nothing);
        make(&cluster).unwrap();
        fs::write(cluster.join("PG_VERSION"), "18").unwrap();
        assert_eq!(content(&cluster).unwrap(), Content::Cluster);
    }
}
