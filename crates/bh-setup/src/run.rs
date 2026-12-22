//! Does a command and tells how it went: on the screen for a person, as JSON for an installer,
//! and in `setup.log` beside the log of the service.

use std::io;
use std::path::Path;

use bh_config::Settings;
use bh_log::{Level, Options};
use bh_model::error::ApiError;
use bh_model::service::{RecordingRole, ServiceKind};
use bh_node::service_name;
use serde_json::json;

use crate::arguments::{Call, Command};
use crate::{database, exit, folders, platform, print};

/// Takes one line for each step.
pub(crate) struct Report {
    json: bool,
    logged: bool,
    steps: Vec<String>,
}

impl Report {
    pub(crate) fn step(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.logged {
            bh_log::info!("{text}");
        }
        if !self.json {
            print(io::stdout(), &printable(&text));
        }
        self.steps.push(text);
    }
}

/// Does the command and gives the exit code.
pub(crate) fn run(call: Call) -> u8 {
    let mut report = Report {
        json: call.json,
        logged: start_log(&call.command),
        steps: Vec::new(),
    };
    let done = perform(&call.command, &mut report);
    let code = match &done {
        Ok(()) => {
            if call.json {
                let answer = json!({ "done": true, "steps": report.steps });
                print(io::stdout(), &answer.to_string());
            }
            exit::OK
        }
        Err(error) => {
            let line = format!("{} [{}]", error.error, error.code);
            if report.logged {
                bh_log::error!("{line}");
            }
            print(io::stderr(), &printable(&line));
            if call.json
                && let Ok(body) = serde_json::to_string(error)
            {
                print(io::stdout(), &body);
            }
            exit::FAILED
        }
    };
    bh_log::flush();
    code
}

/// Whether there is a log. The commands that remove something make no folder for it, and the
/// one that deletes the log folder keeps no file in it open.
fn start_log(command: &Command) -> bool {
    let service = command.service();
    let folder = bh_config::places(service).log_folder;
    let wanted = match command {
        Command::SettingsInit { .. } | Command::DatabasePrepare(_) => true,
        Command::DatabaseRemove(_) => folder.is_dir(),
        Command::RemoveData { .. } => false,
    };
    if !wanted {
        return false;
    }
    let started = bh_log::init(Options {
        folder,
        file_stem: "setup".to_owned(),
        level: Level::Info,
        stderr: false,
    });
    match started {
        Ok(()) => {
            let version = env!("CARGO_PKG_VERSION");
            bh_log::info!("bh-setup {version} starts: {command:?}.");
            true
        }
        // The work matters more than its log.
        Err(problem) => {
            print(io::stderr(), &problem.to_string());
            false
        }
    }
}

fn perform(command: &Command, report: &mut Report) -> Result<(), ApiError> {
    match command {
        Command::SettingsInit {
            service,
            role,
            port,
        } => init(*service, *role, *port, report),
        Command::DatabasePrepare(place) => database::prepare(place, report),
        Command::DatabaseRemove(place) => database::remove(place, report),
        Command::RemoveData { service } => {
            folders::remove(&bh_config::places(*service))?;
            let service = service_name(*service);
            report.step(format!("The data of the {service} server is removed."));
            Ok(())
        }
    }
}

fn init(
    service: ServiceKind,
    role: Option<RecordingRole>,
    port: Option<u16>,
    report: &mut Report,
) -> Result<(), ApiError> {
    let places = bh_config::places(service);
    folders::ensure(&places, report)?;
    let file = &places.settings_file;
    let there = file
        .try_exists()
        .map_err(|reason| crate::error::file_failed(file, "read", reason))?;
    if there {
        if let Some(role) = role
            && change_role(file, service, role)?
        {
            platform::own(file)?;
            report.step(format!(
                "The new role is in the settings {}.",
                file.display()
            ));
        } else {
            report.step(format!("The settings {} are kept.", file.display()));
        }
        return Ok(());
    }
    bh_config::save(file, &first_settings(service, role, port)).map_err(|p| p.api_error())?;
    platform::own(file)?;
    report.step(format!("The settings {} are made.", file.display()));
    Ok(())
}

/// Whether the file had to be changed. Another package or another choice in the installer makes an
/// active server a failover server, and the other way round.
fn change_role(file: &Path, service: ServiceKind, role: RecordingRole) -> Result<bool, ApiError> {
    let mut settings = bh_config::load(file, service).map_err(|p| p.api_error())?;
    // A recording server without a role is active.
    if settings.role.unwrap_or(RecordingRole::Active) == role {
        return Ok(false);
    }
    settings.role = Some(role);
    bh_config::save(file, &settings).map_err(|p| p.api_error())?;
    Ok(true)
}

fn first_settings(
    service: ServiceKind,
    role: Option<RecordingRole>,
    port: Option<u16>,
) -> Settings {
    let mut settings = Settings::defaults(service);
    settings.role = role;
    if let Some(port) = port {
        settings.port = port;
    }
    settings
}

/// Text of other programs must not steer the terminal.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use bh_config::Management;
    use bh_node::testing::Folder;

    use super::*;

    #[test]
    fn another_role_changes_an_existing_file_and_nothing_else_in_it() {
        use RecordingRole::{Active, Failover};
        let folder = Folder::new();
        let file = folder.places().settings_file;
        let mut before = first_settings(ServiceKind::Recording, None, Some(7500));
        before.management = Some(Management {
            address: "vms.example:7443".to_owned(),
            fingerprint: None,
        });
        bh_config::save(&file, &before).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!change_role(&file, ServiceKind::Recording, Active).unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

        assert!(change_role(&file, ServiceKind::Recording, Failover).unwrap());
        before.role = Some(Failover);
        let load = || bh_config::load(&file, ServiceKind::Recording).unwrap();
        assert_eq!(load(), before);
        assert!(change_role(&file, ServiceKind::Recording, Active).unwrap());
        assert_eq!(load().role, Some(Active));
    }

    #[test]
    fn the_first_settings_hold_what_was_asked() {
        let made = first_settings(ServiceKind::Recording, Some(RecordingRole::Failover), None);
        assert_eq!(made.role, Some(RecordingRole::Failover));
        assert_eq!(made.port, bh_config::default_port(ServiceKind::Recording));
        let made = first_settings(ServiceKind::Management, None, Some(8443));
        assert_eq!((made.role, made.port), (None, 8443));
        assert!(made.check(ServiceKind::Management).is_ok());
    }

    #[test]
    fn control_characters_are_not_printed() {
        assert_eq!(printable("a\u{1b}[2Jb\nc"), "a [2Jb c");
    }
}
