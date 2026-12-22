//! What the installers run to put the first state of a service in place, and to take it away: its
//! folders and settings, and the database of the management server. It may use our crates of layer
//! 0 to 3, `serde_json` and `tokio`, and it runs the programs of Postgres and of the system.
//!
//! It asks nothing and needs administrator or root rights. Every command may run again, as an
//! update does: what is in order is left as it is. The management server is stopped meanwhile,
//! because a running one does not read a connection written into its settings file.
//!
//! Decisions are plain functions in `arguments`, `cluster`, `clusters`, `database` and `sql`.
//! What differs between the systems is in `windows` and `unix`, behind the same functions.

mod arguments;
mod child;
mod cluster;
mod clusters;
mod database;
mod error;
mod folders;
mod run;
mod sql;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use crate::unix as platform;
#[cfg(windows)]
use crate::windows as platform;

use std::io::{self, Write};
use std::process::ExitCode;

use arguments::{Invocation, USAGE};

/// What the process ends with.
mod exit {
    pub(crate) const OK: u8 = 0;
    pub(crate) const FAILED: u8 = 1;
    pub(crate) const USAGE: u8 = 64;
}

/// Runs the command of this process.
pub fn main() -> ExitCode {
    let mut given = Vec::new();
    for argument in std::env::args_os().skip(1) {
        match argument.into_string() {
            Ok(argument) => given.push(argument),
            Err(_) => return misused("An argument is not readable text."),
        }
    }
    match arguments::parse(given, cfg!(windows)) {
        Ok(Invocation::Help) => {
            print(io::stdout(), USAGE);
            ExitCode::from(exit::OK)
        }
        Ok(Invocation::Version) => {
            print(
                io::stdout(),
                concat!("bh-setup ", env!("CARGO_PKG_VERSION")),
            );
            ExitCode::from(exit::OK)
        }
        Ok(Invocation::Call(call)) => ExitCode::from(run::run(call)),
        Err(sentence) => misused(&sentence),
    }
}

fn misused(sentence: &str) -> ExitCode {
    print(io::stderr(), &format!("{sentence}\n{USAGE}"));
    ExitCode::from(exit::USAGE)
}

/// A reader that went away is no reason to fail.
fn print(mut to: impl Write, text: &str) {
    let _ = writeln!(to, "{text}");
}
