//! What is different on Linux: systemd runs the program in the foreground and stops it with
//! SIGTERM, and `systemctl` says how a unit is.

use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tokio::signal::unix::{SignalKind, signal};

use crate::runner::{self, Service};
use crate::{ServiceError, Spec, State, Stop};

/// How long `systemctl` may take to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(3);

/// How often it is looked whether it has.
const LOOK_EVERY: Duration = Duration::from_millis(20);

/// The answer is one word; more is not read.
const ANSWER_BYTES: u64 = 64;

/// The exit code of `systemctl is-active` for a unit there is not. Its word is then "inactive"
/// or "unknown", depending on the version.
const NO_SUCH_UNIT: i32 = 4;

pub(crate) fn under_manager(spec: Spec, service: Service) -> Result<(), ServiceError> {
    runner::in_foreground(&spec, service)
}

/// Requests the stop at the first Ctrl+C or SIGTERM. The task ends with the runtime.
pub(crate) fn listen(stop: &Stop) -> io::Result<()> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let stop = stop.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
        stop.request();
    });
    Ok(())
}

pub(crate) fn query(spec: &Spec) -> State {
    match ask(&unit_name(spec.name)) {
        Some((word, code)) => state_of(&word, code),
        None => State::Unknown,
    }
}

/// The word and the exit code of `systemctl is-active`, or `None` without an answer in time.
fn ask(unit: &str) -> Option<(String, Option<i32>)> {
    let mut child = Command::new("systemctl")
        .args(["is-active", unit])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let until = Instant::now() + ANSWER_WITHIN;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => thread::sleep(LOOK_EVERY),
            _ => {
                // Killed, it ends at once; the wait only takes it out of the process table.
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut word = String::new();
    let mut answer = child.stdout.take()?.take(ANSWER_BYTES);
    answer.read_to_string(&mut word).ok()?;
    Some((word, status.code()))
}

/// "BlickholmManagement" is the unit "blickholm-management.service".
fn unit_name(service: &str) -> String {
    let mut unit = String::new();
    let mut in_word = false;
    for letter in service.chars() {
        let begins = letter.is_ascii_uppercase();
        if begins && in_word {
            unit.push('-');
        }
        in_word = !begins;
        unit.push(letter.to_ascii_lowercase());
    }
    unit.push_str(".service");
    unit
}

fn state_of(word: &str, code: Option<i32>) -> State {
    match word.trim() {
        "active" | "reloading" | "refreshing" => State::Running,
        "activating" => State::Starting,
        "deactivating" => State::Stopping,
        "inactive" | "unknown" if code == Some(NO_SUCH_UNIT) => State::NotInstalled,
        "inactive" | "failed" => State::Stopped,
        _ => State::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::{state_of, unit_name};
    use crate::State;

    #[test]
    fn the_unit_is_named_after_the_service() {
        let management = unit_name("BlickholmManagement");
        assert_eq!(management, "blickholm-management.service");
        let recording = unit_name("BlickholmRecording");
        assert_eq!(recording, "blickholm-recording.service");
        assert_eq!(unit_name("Blickholm"), "blickholm.service");
    }

    #[test]
    fn the_word_of_systemctl_is_read() {
        assert_eq!(state_of("active\n", Some(0)), State::Running);
        assert_eq!(state_of("reloading\n", Some(0)), State::Running);
        assert_eq!(state_of("activating\n", Some(3)), State::Starting);
        assert_eq!(state_of("deactivating\n", Some(3)), State::Stopping);
        assert_eq!(state_of("failed\n", Some(3)), State::Stopped);
        assert_eq!(state_of("", Some(1)), State::Unknown);
    }

    #[test]
    fn a_unit_there_is_not_differs_from_a_stopped_one() {
        assert_eq!(state_of("inactive\n", Some(3)), State::Stopped);
        assert_eq!(state_of("inactive\n", Some(4)), State::NotInstalled);
        assert_eq!(state_of("unknown\n", Some(4)), State::NotInstalled);
    }
}
