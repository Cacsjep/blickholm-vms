//! What `bh-ctl` is started with.

use std::collections::BTreeMap;
use std::fmt;

use bh_model::service::ServiceKind;

pub(crate) const USAGE: &str = "\
Usage: bh-ctl <management|recording> <command> [arguments] [--json]
       bh-ctl help | --version

Commands of both services:
  status
  restart [--wait]
  port [<number>]
  certificate
  certificate exchange <path> [--password <text> | --password-stdin]
  log [--lines <n>]
  log folder

Commands of the management server:
  database
  database set --host <h> --port <n> --name <n> --user <u> (--password <text> | --password-stdin)
  database forget
  setup

Commands of the recording server:
  management
  management set <host:port> [--replace]
  management forget

Exit codes: 0 done, 1 a part is working, 2 failed, 3 no answer, 4 not allowed, 64 wrong usage.";

/// A password. It is never printed, also not by `{:?}`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret(pub(crate) String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Where a password comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Password {
    Given(Secret),
    Stdin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    Status,
    Restart {
        wait: bool,
    },
    PortShow,
    PortSet(i64),
    CertificateShow,
    CertificateExchange {
        path: String,
        password: Option<Password>,
    },
    LogTail {
        lines: Option<u32>,
    },
    LogFolder,
    DatabaseShow,
    DatabaseSet {
        host: String,
        port: i64,
        name: String,
        user: String,
        password: Password,
    },
    DatabaseForget,
    Setup,
    ManagementShow,
    ManagementSet {
        address: String,
        replace: bool,
    },
    ManagementForget,
}

/// One command for one service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Call {
    pub(crate) service: ServiceKind,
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
const WITH_VALUE: [&str; 6] = [
    "--host",
    "--port",
    "--name",
    "--user",
    "--password",
    "--lines",
];
const WITHOUT_VALUE: [&str; 6] = [
    "--json",
    "--wait",
    "--replace",
    "--password-stdin",
    "--help",
    "--version",
];

/// The options that are left to be taken by the command.
struct Options(BTreeMap<&'static str, String>);

impl Options {
    fn take(&mut self, name: &str) -> Option<String> {
        self.0.remove(name)
    }

    fn flag(&mut self, name: &str) -> bool {
        self.take(name).is_some()
    }

    fn needed(&mut self, name: &str) -> Result<String, String> {
        self.take(name)
            .ok_or_else(|| format!("The command needs {name}."))
    }

    fn password(&mut self) -> Result<Option<Password>, String> {
        let given = self.take("--password");
        match (given, self.flag("--password-stdin")) {
            (Some(_), true) => Err("Give --password or --password-stdin, not both.".to_owned()),
            (Some(text), false) => Ok(Some(Password::Given(Secret(text)))),
            (None, true) => Ok(Some(Password::Stdin)),
            (None, false) => Ok(None),
        }
    }
}

/// Reads the arguments after the name of the program. The error is one sentence. It never repeats
/// a word that could be a password.
pub(crate) fn parse(given: impl IntoIterator<Item = String>) -> Result<Invocation, String> {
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
            // Only the name: after `=` there could be a password.
            let name = argument.split('=').next().unwrap_or_default();
            return Err(format!("There is no option {name:?}."));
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
    let mut words = words.into_iter();
    let service = match words.next().as_deref() {
        Some("management") => ServiceKind::Management,
        Some("recording") => ServiceKind::Recording,
        Some(other) => {
            return Err(format!(
                "{other:?} is no service: it is management or recording."
            ));
        }
        None => return Err("Say which service: management or recording.".to_owned()),
    };
    let words: Vec<String> = words.collect();
    let command = command(&words, &mut options)?;
    if let Some(name) = options.0.keys().next() {
        return Err(format!("{name} does not belong to this command."));
    }
    fits(service, &command)?;
    Ok(Invocation::Call(Call {
        service,
        command,
        json,
    }))
}

fn command(words: &[String], options: &mut Options) -> Result<Command, String> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    Ok(match words.as_slice() {
        ["status"] => Command::Status,
        ["restart"] => Command::Restart {
            wait: options.flag("--wait"),
        },
        ["port"] => Command::PortShow,
        ["port", port] => Command::PortSet(number(port)?),
        ["certificate"] => Command::CertificateShow,
        ["certificate", "exchange", path] => Command::CertificateExchange {
            path: (*path).to_owned(),
            password: options.password()?,
        },
        ["certificate", "exchange"] => {
            return Err("certificate exchange needs the path of the file.".to_owned());
        }
        ["log"] => Command::LogTail {
            lines: match options.take("--lines") {
                Some(lines) => Some(
                    lines
                        .parse()
                        .map_err(|_| format!("--lines needs a number, not {lines:?}."))?,
                ),
                None => None,
            },
        },
        ["log", "folder"] => Command::LogFolder,
        ["database"] => Command::DatabaseShow,
        ["database", "set"] => Command::DatabaseSet {
            host: options.needed("--host")?,
            port: number(&options.needed("--port")?)?,
            name: options.needed("--name")?,
            user: options.needed("--user")?,
            password: options
                .password()?
                .ok_or_else(|| "The command needs --password or --password-stdin.".to_owned())?,
        },
        ["database", "forget"] => Command::DatabaseForget,
        ["setup"] => Command::Setup,
        ["management"] => Command::ManagementShow,
        ["management", "set", address] => Command::ManagementSet {
            address: (*address).to_owned(),
            replace: options.flag("--replace"),
        },
        ["management", "set"] => {
            return Err("management set needs the address, host:port.".to_owned());
        }
        ["management", "forget"] => Command::ManagementForget,
        [] => return Err("Say what to do: a command is missing.".to_owned()),
        // The further words are not repeated: one of them could be a password.
        [first, ..] => {
            return Err(format!(
                "There is no command like this that starts with {first:?}."
            ));
        }
    })
}

/// A port as typed. The service says which numbers it takes.
fn number(text: &str) -> Result<i64, String> {
    text.parse()
        .map_err(|_| format!("{text:?} is not a number."))
}

fn fits(service: ServiceKind, command: &Command) -> Result<(), String> {
    let (only, name) = match command {
        Command::DatabaseShow | Command::DatabaseSet { .. } | Command::DatabaseForget => {
            (ServiceKind::Management, "database")
        }
        Command::Setup => (ServiceKind::Management, "setup"),
        Command::ManagementShow | Command::ManagementSet { .. } | Command::ManagementForget => {
            (ServiceKind::Recording, "management")
        }
        _ => return Ok(()),
    };
    if service == only {
        return Ok(());
    }
    let only = bh_node::service_name(only);
    Err(format!(
        "The command {name} is only for the {only} service."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Invocation, String> {
        parse(line.split_whitespace().map(str::to_owned))
    }

    fn command_of(line: &str) -> Command {
        match read(line) {
            Ok(Invocation::Call(call)) => call.command,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn every_command_is_read() {
        let cases = [
            ("management status", Command::Status),
            ("recording restart --wait", Command::Restart { wait: true }),
            ("recording port", Command::PortShow),
            ("management port 8443", Command::PortSet(8443)),
            ("management certificate", Command::CertificateShow),
            ("management log", Command::LogTail { lines: None }),
            (
                "management log --lines 5",
                Command::LogTail { lines: Some(5) },
            ),
            ("recording log folder", Command::LogFolder),
            ("management database", Command::DatabaseShow),
            ("management database forget", Command::DatabaseForget),
            ("management setup", Command::Setup),
            ("recording management", Command::ManagementShow),
            ("recording management forget", Command::ManagementForget),
            (
                "recording management set vms.example:7443 --replace",
                Command::ManagementSet {
                    address: "vms.example:7443".to_owned(),
                    replace: true,
                },
            ),
            (
                "management certificate exchange a.pfx --password-stdin",
                Command::CertificateExchange {
                    path: "a.pfx".to_owned(),
                    password: Some(Password::Stdin),
                },
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(command_of(line), expected, "{line}");
        }
    }

    #[test]
    fn a_database_takes_all_its_values() {
        let line = "management database set --host db.example --port 5432 --name vms --user u \
                    --password --json";
        let expected = Command::DatabaseSet {
            host: "db.example".to_owned(),
            port: 5432,
            name: "vms".to_owned(),
            user: "u".to_owned(),
            password: Password::Given(Secret("--json".to_owned())),
        };
        assert_eq!(command_of(line), expected);
        assert!(!format!("{expected:?}").contains("--json"));
    }

    #[test]
    fn help_version_and_json() {
        assert_eq!(read("help"), Ok(Invocation::Help));
        assert_eq!(read("management status --help"), Ok(Invocation::Help));
        assert_eq!(read("--version"), Ok(Invocation::Version));
        assert!(matches!(
            read("--json management status"),
            Ok(Invocation::Call(Call { json: true, .. }))
        ));
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        for line in [
            "",
            "camera status",
            "management",
            "management dance",
            "management status now",
            "management status --wait",
            "management port many",
            "management log --lines",
            "recording database",
            "recording setup",
            "management management",
            "recording management set",
            "management certificate exchange",
            "management database set --host h --port 1 --name n --user u",
            "management certificate exchange a --password x --password-stdin",
            "management status --json --json",
        ] {
            assert!(read(line).is_err(), "{line:?} was accepted");
        }
    }

    #[test]
    fn a_refusal_does_not_repeat_a_password() {
        for line in [
            "management database set --password=hunter2",
            "management database set hunter2",
            "management certificate exchange a.pfx hunter2",
            "management status --password hunter2",
        ] {
            let sentence = read(line).unwrap_err();
            assert!(!sentence.contains("hunter2"), "{sentence}");
        }
    }
}
