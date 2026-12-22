//! What the tray app asks of Linux: message, file dialog, administrator rights, the folders of the
//! user, the web view.

use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bh_model::error::ApiError;
use tao::platform::unix::WindowExtUnix;
use tao::window::{Icon, Window, WindowBuilder};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtUnix};

use crate::protocol::Refusal;
use crate::texts::Language;

/// Whoever is in it may use the local channel, and with it every route for administrators.
const GROUP: &str = "blickholm";
const CERTIFICATES: &str = "*.pfx *.p12 *.pem *.crt *.cer";

/// Where the tray app keeps files of this user.
pub(crate) fn user_folder() -> Option<PathBuf> {
    folder_of("XDG_CACHE_HOME")
        .or_else(|| folder_of("HOME").map(|home| home.join(".cache")))
        .map(|base| base.join("blickholm-vms"))
}

/// Where the lock of the running instance lies.
pub(crate) fn runtime_folder() -> Option<PathBuf> {
    folder_of("XDG_RUNTIME_DIR").map(|base| base.join("blickholm-vms"))
}

fn folder_of(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
}

/// Whether the service lets this process use the routes for administrators: root and the group.
pub(crate) fn is_administrator() -> bool {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    may_administrate(&read("/proc/self/status"), &read("/etc/group"))
}

/// From the texts of `/proc/self/status` and `/etc/group`.
fn may_administrate(status: &str, groups: &str) -> bool {
    let ids = |field: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(field))
            .unwrap_or_default()
            .split_whitespace()
    };
    // Of the four user ids the second is the effective one.
    if ids("Uid:").nth(1) == Some("0") {
        return true;
    }
    let group = groups.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next() == Some(GROUP))
            .then(|| fields.nth(1))
            .flatten()
    });
    group.is_some_and(|group| {
        ids("Gid:").nth(1) == Some(group) || ids("Groups:").any(|id| id == group)
    })
}

/// The language of the session, when the tray app has it. The first variable that is set counts.
pub(crate) fn language() -> Option<Language> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .and_then(|value| Language::parse(&value))
}

/// Linux has no common way to ask, and the panels of the usual desktops are dark.
pub(crate) fn is_taskbar_light() -> bool {
    false
}

/// Panels show 16 to 48 pixels and scale the picture themselves.
pub(crate) fn tray_icon_side() -> u32 {
    48
}

/// The icon of the window is the one of the taskbar too.
pub(crate) fn with_taskbar_icon(builder: WindowBuilder, _icon: Option<Icon>) -> WindowBuilder {
    builder
}

/// Puts the web view into the window.
pub(crate) fn build_view<'a>(
    builder: WebViewBuilder<'a>,
    window: &'a Window,
) -> wry::Result<WebView> {
    // Through GTK, because the other way works with X11 only.
    let place = window
        .default_vbox()
        .ok_or(wry::Error::UnsupportedWindowHandle)?;
    builder.build_gtk(place)
}

/// Shows a message and waits until it is closed. Without a program for it the log must do.
pub(crate) fn show_error(sentence: &str) {
    let zenity = ["--error", "--no-markup", "--title=Blickholm VMS", "--text"];
    let kdialog = ["--title", "Blickholm VMS", "--error"];
    let is_shown = |program: &str, arguments: &[&str]| {
        Command::new(program)
            .args(arguments)
            .arg(sentence)
            .status()
            .is_ok()
    };
    if !is_shown("zenity", &zenity) && !is_shown("kdialog", &kdialog) {
        bh_log::warn!("No program to show a message: neither zenity nor kdialog is installed.");
    }
}

pub(crate) fn open_folder(folder: &Path) -> io::Result<()> {
    let mut opener = Command::new("xdg-open")
        .arg(folder)
        .stdin(Stdio::null())
        .spawn()?;
    // Some file managers keep it running, so it is waited for apart; its end must be collected.
    std::thread::Builder::new()
        .spawn(move || opener.wait())
        .map(|_| ())
}

/// How long `xdg-open` has to say that it failed. With some browsers it runs as long as they do.
const OPEN_LIMIT: Duration = Duration::from_secs(3);

/// Opens an address in the browser the person has chosen for the desktop.
pub(crate) fn open_address(address: &str) -> io::Result<()> {
    // Its output is not shown: a browser writes there for as long as it runs.
    let mut opener = Command::new("xdg-open")
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| io::Error::new(error.kind(), format!("xdg-open: {error}")))?;
    let began = Instant::now();
    while began.elapsed() < OPEN_LIMIT {
        match opener.try_wait()? {
            Some(ended) if ended.success() => return Ok(()),
            Some(ended) => {
                return Err(io::Error::other(format!("xdg-open ended with {ended}")));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    std::thread::Builder::new()
        .spawn(move || opener.wait())
        .map(|_| ())
}

/// Lets the person choose the file of a certificate; nothing when they cancel. It waits for them.
pub(crate) fn choose_certificate() -> Result<Option<PathBuf>, Refusal> {
    let filter = format!("--file-filter={CERTIFICATES}");
    let programs: [(&str, &[&str]); 2] = [
        ("zenity", &["--file-selection", &filter]),
        ("kdialog", &["--getopenfilename", ".", CERTIFICATES]),
    ];
    for (program, arguments) in programs {
        let output = match Command::new(program).args(arguments).output() {
            Ok(output) => output,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(dialog_failed(program, &error.to_string())),
        };
        return match output.status.code() {
            Some(0) => Ok(path_from(output.stdout)),
            // Both end with 1 when the person cancels.
            Some(1) => Ok(None),
            _ => {
                let said = String::from_utf8_lossy(&output.stderr);
                Err(dialog_failed(program, said.trim()))
            }
        };
    }
    Err(Refusal::new(
        501,
        ApiError::new(
            "tray.no_file_dialog",
            "This computer has no program to choose a file: type the path, or install the package \
             zenity or kdialog.",
        ),
    ))
}

fn dialog_failed(program: &str, reason: &str) -> Refusal {
    let sentence = format!("{program} could not show the window to choose a file: {reason}");
    let error = ApiError::new("tray.dialog_failed", sentence).with("reason", reason);
    Refusal::new(500, error)
}

/// The path that a dialog printed, without the end of its line.
fn path_from(printed: Vec<u8>) -> Option<PathBuf> {
    let printed = OsString::from_vec(printed);
    let bytes = printed.as_bytes();
    let path = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    (!path.is_empty()).then(|| PathBuf::from(OsString::from_vec(path.to_vec())))
}

/// Linux gives the rights by group and not for one start of a program.
pub(crate) fn elevate(_service: &str) -> Result<(), Refusal> {
    let sentence = format!(
        "On Linux the rights come from the group {GROUP}: add your user to it with \"sudo usermod \
         -aG {GROUP} <user>\", then sign out and in again."
    );
    let error = ApiError::new("tray.elevation_by_group", sentence).with("group", GROUP);
    Err(Refusal::new(501, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUPS: &str = "root:x:0:\nblickholm-old:x:7:\nblickholm:x:998:somebody\n";

    fn status(user: u32, groups: &str) -> String {
        format!("Name:\tbh-tray\nUid:\t1\t{user}\t1\t1\nGid:\t5\t5\t5\t5\nGroups:\t{groups} \n")
    }

    #[test]
    fn root_and_the_group_may_administrate() {
        assert!(may_administrate(&status(0, ""), ""));
        assert!(may_administrate(&status(1000, "27 998"), GROUPS));
        assert!(may_administrate(&status(1000, ""), "blickholm:x:5:"));
        assert!(!may_administrate(&status(1000, "7 27 99"), GROUPS));
        assert!(!may_administrate(&status(1000, "27 998"), ""));
        assert!(!may_administrate("", ""));
    }

    #[test]
    fn a_printed_path_loses_only_the_end_of_its_line() {
        let path = |text: &str| path_from(text.as_bytes().to_vec());
        assert_eq!(path("/a b.pem\n"), Some("/a b.pem".into()));
        assert_eq!(path("/a.pem"), Some("/a.pem".into()));
        assert_eq!(path("\n"), None);
    }

    #[test]
    fn elevation_names_the_group() {
        let refusal = elevate("management").unwrap_err();
        assert_eq!(refusal.status, 501);
        assert!(refusal.error.error.contains(GROUP));
    }
}
