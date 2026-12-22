//! The name of this computer, as other servers and the certificate use it.

use bh_model::error::ModelError;
use bh_model::service::HostName;

pub(crate) fn host_name() -> Result<HostName, ModelError> {
    HostName::parse(&cleaned(&system_name()))
}

/// Cut to 15 characters by Windows; the full name needs a call into the system.
#[cfg(windows)]
fn system_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

#[cfg(not(windows))]
fn system_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default()
}

/// The nearest name `HostName` takes. Systems allow more, Windows for example an underscore, and
/// a service must not fail to start because of the name of its computer.
fn cleaned(name: &str) -> String {
    let edge = ['-', '.'];
    let allowed: String = name
        .trim()
        .chars()
        .take(253)
        .map(|c| {
            if c.is_ascii_alphanumeric() || edge.contains(&c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = allowed.trim_matches(edge);
    if name.is_empty() {
        "localhost".to_owned()
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_becomes_a_valid_one() {
        let (long, cut) = ("a".repeat(300), "a".repeat(253));
        for (given, expected) in [
            ("VMS-01\n", "VMS-01"),
            ("vms_01.example", "vms-01.example"),
            ("_vms_", "vms"),
            ("", "localhost"),
            ("---", "localhost"),
            ("Gerät", "Ger-t"),
            (long.as_str(), cut.as_str()),
        ] {
            assert_eq!(cleaned(given), expected);
            assert!(HostName::parse(&cleaned(given)).is_ok(), "{given:?}");
        }
        assert!(host_name().is_ok());
    }
}
