//! Starting cargo: the one that started xtask, or the one in the path.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// A cargo command with these arguments, in the root of the workspace.
pub fn command(root: &Path, args: &[&str]) -> Command {
    let program = std::env::var_os("CARGO")
        .filter(|program| !program.is_empty())
        .unwrap_or_else(|| OsString::from("cargo"));
    let mut command = Command::new(program);
    command.args(args).current_dir(root);
    command
}

/// The sentence for a program that did not start.
pub fn not_started(name: &str, error: &std::io::Error) -> String {
    format!("`{name}` could not be started: {error}. Check that Rust is installed and in the path.")
}
