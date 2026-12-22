//! What `bh-setup` is started with.

use std::collections::BTreeMap;
use std::path::PathBuf;

use bh_model::service::{RecordingRole, ServiceKind};

pub(crate) const USAGE: &str = "\
Usage: bh-setup <command> [arguments] [--json]
       bh-setup help | --version

  settings init --service <management|recording> [--role <active|failover>] [--port <n>]
  database prepare [--postgres-dir <folder>] [--cluster-dir <folder>] [--port <n>]
  database remove [--postgres-dir <folder>] [--cluster-dir <folder>]
  remove-data --service <management|recording>

The two folders exist only on Windows, where the installer brings Postgres.
An existing settings file is kept; only --role is written into it.
It needs administrator or root rights. Stop the service first.

Exit codes: 0 done, 1 failed, 64 wrong usage.";

/// Where Postgres is, as far as the installer says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) postgres_dir: Option<PathBuf>,
    pub(crate) cluster_dir: Option<PathBuf>,
    pub(crate) port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    SettingsInit {
        service: ServiceKind,
        role: Option<RecordingRole>,
        port: Option<u16>,
    },
    DatabasePrepare(Place),
    DatabaseRemove(Place),
    RemoveData {
        service: ServiceKind,
    },
}

impl Command {
    /// The service whose log gets the lines.
    pub(crate) fn service(&self) -> ServiceKind {
        match self {
            Self::SettingsInit { service, .. } | Self::RemoveData { service } => *service,
            Self::DatabasePrepare(_) | Self::DatabaseRemove(_) => ServiceKind::Management,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Call {
    pub(crate) command: Command,
    pub(crate) json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Invocation {
    Help,
    Version,
    Call(Call),
}

/// The options that take the next argument as their value, whatever it looks like.
const WITH_VALUE: [&str; 5] = [
    "--service",
    "--role",
    "--port",
    "--postgres-dir",
    "--cluster-dir",
];
const WITHOUT_VALUE: [&str; 3] = ["--json", "--help", "--version"];

/// The options that are left to be taken by the command.
struct Options(BTreeMap<&'static str, String>);

impl Options {
    fn take(&mut self, name: &str) -> Option<String> {
        self.0.remove(name)
    }

    fn flag(&mut self, name: &str) -> bool {
        self.take(name).is_some()
    }

    fn service(&mut self) -> Result<ServiceKind, String> {
        match self.take("--service").as_deref() {
            Some("management") => Ok(ServiceKind::Management),
            Some("recording") => Ok(ServiceKind::Recording),
            Some(other) => Err(format!(
                "{other:?} is no service: it is management or recording."
            )),
            None => Err("The command needs --service.".to_owned()),
        }
    }

    fn role(&mut self) -> Result<Option<RecordingRole>, String> {
        match self.take("--role").as_deref() {
            None => Ok(None),
            Some("active") => Ok(Some(RecordingRole::Active)),
            Some("failover") => Ok(Some(RecordingRole::Failover)),
            Some(other) => Err(format!("{other:?} is no role: it is active or failover.")),
        }
    }

    fn port(&mut self) -> Result<Option<u16>, String> {
        let Some(text) = self.take("--port") else {
            return Ok(None);
        };
        match text.parse() {
            Ok(port) if port != 0 => Ok(Some(port)),
            _ => Err(format!(
                "{text:?} is not a port: give a number from 1 to 65535."
            )),
        }
    }

    /// A service works with the folder later and starts elsewhere, so the path must be whole.
    fn folder(&mut self, name: &str, windows: bool) -> Result<Option<PathBuf>, String> {
        let Some(text) = self.take(name) else {
            return Ok(None);
        };
        if !windows {
            return Err(format!(
                "{name} is only for Windows: here the Postgres of the system is used."
            ));
        }
        let path = PathBuf::from(&text);
        if !path.is_absolute() {
            return Err(format!("{name} needs a whole path, not {text:?}."));
        }
        Ok(Some(path))
    }

    fn place(&mut self, windows: bool) -> Result<Place, String> {
        Ok(Place {
            postgres_dir: self.folder("--postgres-dir", windows)?,
            cluster_dir: self.folder("--cluster-dir", windows)?,
            port: None,
        })
    }
}

/// Reads the arguments after the name of the program. The error is one sentence.
pub(crate) fn parse(
    given: impl IntoIterator<Item = String>,
    windows: bool,
) -> Result<Invocation, String> {
    let mut given = given.into_iter();
    let mut words = Vec::new();
    let mut options = Options(BTreeMap::new());
    while let Some(argument) = given.next() {
        if !argument.starts_with("--") && argument != "-h" {
            words.push(argument);
            continue;
        }
        let (name, value) = if let Some(name) = WITH_VALUE.iter().find(|n| **n == argument) {
            let value = given
                .next()
                .ok_or_else(|| format!("{name} needs a value after it."))?;
            (*name, value)
        } else if let Some(name) = WITHOUT_VALUE.iter().find(|n| **n == argument) {
            (*name, String::new())
        } else if argument == "-h" {
            ("--help", String::new())
        } else {
            return Err(format!("There is no option {argument:?}."));
        };
        if options.0.insert(name, value).is_some() {
            return Err(format!("{name} is given twice."));
        }
    }
    if options.flag("--help") || words.first().is_some_and(|word| word == "help") {
        return Ok(Invocation::Help);
    }
    if options.flag("--version") {
        return Ok(Invocation::Version);
    }
    let json = options.flag("--json");
    let command = command(&words, &mut options, windows)?;
    if let Some(name) = options.0.keys().next() {
        return Err(format!("{name} does not belong to this command."));
    }
    Ok(Invocation::Call(Call { command, json }))
}

fn command(words: &[String], options: &mut Options, windows: bool) -> Result<Command, String> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["settings", "init"] => {
            let service = options.service()?;
            let role = options.role()?;
            if service == ServiceKind::Management && role.is_some() {
                return Err("--role is only for the recording service.".to_owned());
            }
            Ok(Command::SettingsInit {
                service,
                role,
                port: options.port()?,
            })
        }
        ["database", "prepare"] => {
            let mut place = options.place(windows)?;
            place.port = options.port()?;
            Ok(Command::DatabasePrepare(place))
        }
        ["database", "remove"] => Ok(Command::DatabaseRemove(options.place(windows)?)),
        ["remove-data"] => Ok(Command::RemoveData {
            service: options.service()?,
        }),
        [] => Err("Say what to do: a command is missing.".to_owned()),
        other => Err(format!("There is no command {:?}.", other.join(" "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str, windows: bool) -> Result<Invocation, String> {
        parse(line.split_whitespace().map(str::to_owned), windows)
    }

    fn command_of(line: &str) -> Command {
        match read(line, true) {
            Ok(Invocation::Call(call)) => call.command,
            other => panic!("{line}: {other:?}"),
        }
    }

    /// Whole on the system the test runs on.
    fn whole(name: &str) -> String {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        format!("{root}{name}")
    }

    #[test]
    fn every_command_is_read() {
        assert_eq!(
            command_of("settings init --service recording --role failover --port 7500"),
            Command::SettingsInit {
                service: ServiceKind::Recording,
                role: Some(RecordingRole::Failover),
                port: Some(7500),
            }
        );
        assert_eq!(
            command_of("remove-data --service management"),
            Command::RemoveData {
                service: ServiceKind::Management
            }
        );
        let (postgres, cluster) = (whole("pg"), whole("cluster"));
        let folders = format!("--postgres-dir {postgres} --cluster-dir {cluster}");
        let place = Place {
            postgres_dir: Some(postgres.into()),
            cluster_dir: Some(cluster.into()),
            port: None,
        };
        assert_eq!(
            command_of(&format!("database remove {folders}")),
            Command::DatabaseRemove(place.clone())
        );
        assert_eq!(
            command_of(&format!("database prepare --port 54400 {folders}")),
            Command::DatabasePrepare(Place {
                port: Some(54400),
                ..place
            })
        );
    }

    #[test]
    fn help_version_and_json() {
        assert_eq!(read("help", true), Ok(Invocation::Help));
        assert_eq!(read("database prepare -h", true), Ok(Invocation::Help));
        assert_eq!(read("--version", true), Ok(Invocation::Version));
        assert!(matches!(
            read("--json database prepare", false),
            Ok(Invocation::Call(Call { json: true, .. }))
        ));
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        for line in [
            "",
            "settings",
            "settings init",
            "settings init --service camera",
            "settings init --service management --role active",
            "settings init --service recording --role spare",
            "settings init --service recording --port 0",
            "settings init --service recording --port 70000",
            "database",
            "database prepare now",
            "database prepare --service management",
            "database prepare --postgres-dir",
            "database prepare --postgres-dir pg",
            "database remove --port 54320",
            "remove-data",
            "remove-data --service management --service recording",
            "remove-data --service management --force",
        ] {
            assert!(read(line, true).is_err(), "{line:?} was accepted");
        }
    }

    #[test]
    fn the_folders_of_postgres_are_only_for_windows() {
        let line = format!("database prepare --cluster-dir {}", whole("cluster"));
        assert!(read(&line, true).is_ok());
        assert!(read(&line, false).unwrap_err().contains("only for Windows"));
    }
}
