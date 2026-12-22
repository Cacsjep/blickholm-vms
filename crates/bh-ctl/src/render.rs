//! The answers of a service as lines for a person, and what a status means for the exit code.

use bh_model::error::ApiError;
use bh_model::service::{RecordingRole, ServiceKind};
use bh_node::{
    CertificateView, DatabaseView, LogPlace, LogTail, PartState, Restarting, SettingsView, Status,
    service_name,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::arguments::Command;
use crate::exit;

/// The last second of the year 9999.
const LAST_SECOND: u64 = 253_402_300_799;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) lines: Vec<String>,
    pub(crate) code: u8,
}

/// The answer of `GET /local/setup`.
#[derive(Deserialize)]
struct Setup {
    needed: bool,
}

/// The parts of the answer about the management server that are shown.
#[derive(Deserialize)]
struct Link {
    address: Option<String>,
    fingerprint: Option<String>,
    state: String,
    why: Option<ApiError>,
}

fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, serde_json::Error> {
    serde_json::from_slice(body)
}

/// What a good answer to this command says.
pub(crate) fn answer(command: &Command, body: &[u8]) -> Result<Shown, serde_json::Error> {
    let mut code = exit::OK;
    let lines = match command {
        Command::Status => {
            let status: Status = read(body)?;
            code = status_code(&status);
            status_lines(&status)
        }
        Command::Restart { .. } => {
            let answer: Restarting = read(body)?;
            vec![line("restarting", yes(answer.restarting))]
        }
        Command::PortShow => port_lines(&read(body)?),
        Command::PortSet(_) => {
            let settings: SettingsView = read(body)?;
            let mut lines = port_lines(&settings);
            if settings.restart_needed {
                let note = "restart the service for the new port to be used";
                lines.push(line("note", note));
            }
            lines
        }
        Command::DatabaseShow | Command::DatabaseSet { .. } | Command::DatabaseForget => {
            let settings: SettingsView = read(body)?;
            database_lines(settings.database.as_ref())
        }
        Command::CertificateShow | Command::CertificateExchange { .. } => {
            certificate_lines(&read(body)?)
        }
        Command::LogTail { .. } => read::<LogTail>(body)?.lines,
        Command::LogFolder => vec![line("folder", &read::<LogPlace>(body)?.folder)],
        Command::Setup => setup_lines(&read(body)?),
        Command::ManagementShow | Command::ManagementSet { .. } | Command::ManagementForget => {
            link_lines(&read(body)?)
        }
    };
    Ok(Shown { lines, code })
}

/// 2 when any part failed, else 1 when any is working, else 0.
pub(crate) fn status_code(status: &Status) -> u8 {
    let code = |state: &PartState| match state {
        PartState::Ok => exit::OK,
        PartState::Working { .. } => exit::WORKING,
        PartState::Failed { .. } => exit::FAILED,
    };
    let parts = status.parts.iter().map(|part| code(&part.state));
    parts.max().unwrap_or(exit::OK)
}

/// An error as one line: the sentence and its code.
pub(crate) fn error_line(error: &ApiError) -> String {
    if error.code.is_empty() {
        error.error.clone()
    } else {
        format!("{} [{}]", error.error, error.code)
    }
}

/// Text of the other side must not steer the terminal.
pub(crate) fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() && c != '\t' { ' ' } else { c })
        .collect()
}

fn line(name: &str, value: impl AsRef<str>) -> String {
    format!("{name}: {}", value.as_ref())
}

fn yes(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn status_lines(status: &Status) -> Vec<String> {
    let kind: ServiceKind = status.info.kind();
    let mut lines = vec![
        line("service", service_name(kind)),
        line("version", status.info.version()),
        line("name", status.info.name().as_str()),
    ];
    if let Some(role) = status.info.role() {
        let role = match role {
            RecordingRole::Active => "active",
            RecordingRole::Failover => "failover",
        };
        lines.push(line("role", role));
    }
    lines.push(line("running since", utc(status.running_since)));
    lines.push(line("port", status.port.to_string()));
    lines.push(line("restart needed", yes(status.restart_needed)));
    for part in &status.parts {
        let state = match &part.state {
            PartState::Ok => "ok".to_owned(),
            PartState::Working { what } => {
                format!("working: {} [{}]", what.sentence, what.code)
            }
            PartState::Failed { why } => format!("failed: {}", error_line(why)),
        };
        lines.push(line(&format!("part {}", part.name), state));
    }
    lines
}

fn port_lines(settings: &SettingsView) -> Vec<String> {
    vec![
        line("port", settings.port.to_string()),
        line("restart needed", yes(settings.restart_needed)),
    ]
}

fn database_lines(database: Option<&DatabaseView>) -> Vec<String> {
    let Some(database) = database else {
        return vec![line("database", "not set")];
    };
    vec![
        line("host", &database.host),
        line("port", database.port.to_string()),
        line("name", &database.name),
        line("user", &database.user),
        line("password set", yes(database.password_set)),
    ]
}

fn certificate_lines(certificate: &CertificateView) -> Vec<String> {
    vec![
        line("fingerprint", certificate.fingerprint.to_string()),
        line("subject", &certificate.subject),
        line("names", certificate.names.join(", ")),
        line("valid from", &certificate.valid_from),
        line("valid until", &certificate.valid_until),
        line("self signed", yes(certificate.self_signed)),
    ]
}

fn setup_lines(setup: &Setup) -> Vec<String> {
    if !setup.needed {
        return vec![line("setup", "done")];
    }
    let note = "open the web page of the management server and create the administrator";
    vec![line("setup", "needed"), line("note", note)]
}

fn link_lines(link: &Link) -> Vec<String> {
    let mut lines = vec![
        line("address", link.address.as_deref().unwrap_or("not set")),
        line("state", &link.state),
    ];
    if let Some(fingerprint) = &link.fingerprint {
        lines.push(line("fingerprint", fingerprint));
    }
    if let Some(why) = &link.why {
        lines.push(line("why", error_line(why)));
    }
    lines
}

/// Seconds since 1970 as `2026-12-22 14:03:07 UTC`; a number beyond any date as it is.
fn utc(seconds: u64) -> String {
    if seconds > LAST_SECOND {
        return seconds.to_string();
    }
    // Days to a date of the Gregorian calendar, counted in eras of 400 years from 1 March 0000.
    let days = seconds / 86_400 + 719_468;
    let of_era = days % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let from_march = (5 * of_year + 2) / 153;
    let day = of_year - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    let year = year_of_era + days / 146_097 * 400 + u64::from(month <= 2);
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(parts: &str) -> String {
        format!(
            r#"{{"info":{{"kind":"recording","role":"active","name":"vms.example",
            "version":"0.1.0"}},"running_since":1,"port":7443,"restart_needed":false,
            "parts":[{parts}]}}"#
        )
    }

    const OK: &str = r#"{"name":"listener","since":1,"state":"ok"}"#;
    const WORKING: &str = r#"{"name":"database","since":1,"state":"working",
        "what":{"code":"database.connecting","sentence":"Connecting."}}"#;
    const FAILED: &str = r#"{"name":"certificate","since":1,"state":"failed",
        "why":{"code":"certificate.expired","error":"It is over."}}"#;

    #[test]
    fn the_worst_part_gives_the_exit_code() {
        let code = |parts: &[&str]| {
            let body = status(&parts.join(","));
            answer(&Command::Status, body.as_bytes()).unwrap().code
        };
        assert_eq!(code(&[OK]), 0);
        assert_eq!(code(&[OK, WORKING]), 1);
        assert_eq!(code(&[FAILED, WORKING, OK]), 2);
    }

    #[test]
    fn a_status_is_name_and_value() {
        let body = status(&[OK, WORKING, FAILED].join(","));
        let shown = answer(&Command::Status, body.as_bytes()).unwrap();
        assert_eq!(
            shown.lines,
            [
                "service: recording",
                "version: 0.1.0",
                "name: vms.example",
                "role: active",
                "running since: 1970-01-01 00:00:01 UTC",
                "port: 7443",
                "restart needed: no",
                "part listener: ok",
                "part database: working: Connecting. [database.connecting]",
                "part certificate: failed: It is over. [certificate.expired]",
            ]
        );
    }

    #[test]
    fn setup_is_needed_or_done() {
        let shown = |body: &str| answer(&Command::Setup, body.as_bytes()).unwrap().lines;
        assert_eq!(
            shown(r#"{"needed":true}"#),
            [
                "setup: needed",
                "note: open the web page of the management server and create the administrator",
            ]
        );
        assert_eq!(shown(r#"{"needed":false}"#), ["setup: done"]);
    }

    #[test]
    fn dates_and_control_characters() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(951_782_400), "2000-02-29 00:00:00 UTC");
        assert_eq!(utc(1_798_761_599), "2026-12-31 23:59:59 UTC");
        assert_eq!(utc(u64::MAX), u64::MAX.to_string());
        assert_eq!(printable("a\u{1b}[2J\nb"), "a [2J b");
    }
}
