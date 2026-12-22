//! What is decided about the Postgres the installer brings on Windows: its port, its settings,
//! and what the folder of its database holds.

// Only Windows uses it, but its rules are plain and tested on both systems.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

/// Far from 5432, where another Postgres would be.
pub(crate) const FIRST_PORT: u16 = 54320;
pub(crate) const LAST_PORT: u16 = 54419;

/// Everybody proves a password, and only this computer may ask.
pub(crate) const HBA: &str = "\
# Written by Blickholm VMS: only this computer, and only with a password.
host all all 127.0.0.1/32 scram-sha-256
";

/// The wanted port if it is free, else the first free one. The error is the port that is taken,
/// or `None` when no port is free.
pub(crate) fn choose_port(
    wanted: Option<u16>,
    is_free: impl Fn(u16) -> bool,
) -> Result<u16, Option<u16>> {
    match wanted {
        Some(port) if is_free(port) => Ok(port),
        Some(port) => Err(Some(port)),
        None => (FIRST_PORT..=LAST_PORT)
            .find(|port| is_free(*port))
            .ok_or(None),
    }
}

/// What is added at the end of `postgresql.conf`, where a later line counts more than an earlier
/// one. The log files are seven, one for each day of the week, each overwritten after a week.
pub(crate) fn conf_lines(port: u16) -> String {
    format!(
        "\n# Written by Blickholm VMS.\n\
         listen_addresses = '127.0.0.1'\n\
         port = {port}\n\
         password_encryption = 'scram-sha-256'\n\
         logging_collector = on\n\
         log_directory = 'log'\n\
         log_filename = 'postgresql-%a.log'\n\
         log_truncate_on_rotation = on\n\
         log_rotation_age = 1d\n\
         log_rotation_size = 0\n"
    )
}

/// The port in a `postgresql.conf`, which is where it is remembered.
pub(crate) fn port_in(conf: &str) -> Option<u16> {
    conf.lines()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix("port")?.trim_start();
            let value = rest.strip_prefix('=').unwrap_or(rest);
            let value = value.split('#').next()?.trim().trim_matches('\'');
            value.parse().ok().filter(|port| *port != 0)
        })
        .next_back()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Content {
    /// No folder, or an empty one.
    Nothing,
    Cluster,
    /// Files that are not ours to touch.
    Other,
}

/// `names` are the names in the folder; none when it is not there. A cluster is always whole,
/// because it is made beside its folder and moved there at the end.
pub(crate) fn content(names: &[String]) -> Content {
    if names.is_empty() {
        Content::Nothing
    } else if names.iter().any(|name| name == "PG_VERSION") {
        Content::Cluster
    } else {
        Content::Other
    }
}

/// The folder in which a cluster is made.
pub(crate) fn unfinished(cluster: &Path) -> PathBuf {
    let mut name = cluster.as_os_str().to_owned();
    name.push(".new");
    PathBuf::from(name)
}

/// The SID in the answer of `whoami /user /fo csv /nh`: `"computer\user","S-1-5-..."`.
pub(crate) fn sid_in(answer: &str) -> Option<&str> {
    let sid = answer.trim().rsplit(',').next()?.trim_matches('"');
    let is_sid = sid.starts_with("S-1-")
        && sid
            .chars()
            .all(|c| c == 'S' || c == '-' || c.is_ascii_digit());
    is_sid.then_some(sid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_free_port_is_taken() {
        assert_eq!(choose_port(None, |_| true), Ok(FIRST_PORT));
        assert_eq!(choose_port(None, |port| port > 54322), Ok(54323));
        assert_eq!(choose_port(None, |_| false), Err(None));
    }

    #[test]
    fn a_wanted_port_is_taken_or_refused() {
        assert_eq!(choose_port(Some(6000), |_| true), Ok(6000));
        assert_eq!(
            choose_port(Some(6000), |port| port != 6000),
            Err(Some(6000))
        );
    }

    #[test]
    fn the_port_is_found_again() {
        let conf = format!(
            "#port = 5432\t# (change requires restart)\n{}",
            conf_lines(54321)
        );
        assert_eq!(port_in(&conf), Some(54321));
        assert_eq!(port_in("port=1\n port 2 # two\n"), Some(2));
        assert_eq!(port_in("port = '7'\r\n"), Some(7));
        assert_eq!(port_in("#port = 5432\nportable = 3\n"), None);
    }

    #[test]
    fn only_this_computer_and_only_with_a_password() {
        assert!(conf_lines(1).contains("\nlisten_addresses = '127.0.0.1'\n"));
        let rules: Vec<&str> = HBA.lines().filter(|line| !line.starts_with('#')).collect();
        assert_eq!(rules, ["host all all 127.0.0.1/32 scram-sha-256"]);
    }

    #[test]
    fn a_folder_with_other_files_is_told_apart() {
        let names = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        assert_eq!(content(&[]), Content::Nothing);
        assert_eq!(content(&names(&["base", "PG_VERSION"])), Content::Cluster);
        assert_eq!(content(&names(&["holiday.jpg"])), Content::Other);
    }

    #[test]
    fn the_unfinished_folder_lies_beside() {
        let made = unfinished(&Path::new("data").join("postgres"));
        assert_eq!(made, Path::new("data").join("postgres.new"));
    }

    #[test]
    fn the_sid_is_read_in_every_language() {
        let answer = "\"vms\\bediener, zwei\",\"S-1-5-21-1-2-3-1001\"\r\n";
        assert_eq!(sid_in(answer), Some("S-1-5-21-1-2-3-1001"));
        assert_eq!(
            sid_in("\"nt-autorität\\system\",\"S-1-5-18\""),
            Some("S-1-5-18")
        );
        for wrong in ["", "ERROR", "\"a\",\"S-1-5 /grant\""] {
            assert_eq!(sid_in(wrong), None, "{wrong}");
        }
    }
}
