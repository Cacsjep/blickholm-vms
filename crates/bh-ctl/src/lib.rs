//! The command line for a service on the same computer, for a server without a desktop and for
//! automatic tests: what the tray app does, through the same local routes, and nothing else. It
//! may use `bh-model`, `bh-http`, `bh-node` (names and wire shapes), `serde`, `serde_json` and
//! `tokio`.

mod arguments;
mod render;
mod request;
mod run;

use std::io::{self, Write};
use std::process::ExitCode;

use arguments::{Invocation, USAGE};

/// What the process ends with.
mod exit {
    pub(crate) const OK: u8 = 0;
    /// `status`: a part is working on something.
    pub(crate) const WORKING: u8 = 1;
    /// A part failed, or a command was refused or went wrong.
    pub(crate) const FAILED: u8 = 2;
    pub(crate) const NO_ANSWER: u8 = 3;
    pub(crate) const NOT_ALLOWED: u8 = 4;
    pub(crate) const USAGE: u8 = 64;
}

/// Runs the command of this process.
pub fn main() -> ExitCode {
    let mut given = Vec::new();
    for argument in std::env::args_os().skip(1) {
        match argument.into_string() {
            Ok(argument) => given.push(argument),
            // Not repeated: it could be a password.
            Err(_) => return misused("An argument is not readable text."),
        }
    }
    match arguments::parse(given) {
        Ok(Invocation::Help) => {
            print(io::stdout(), USAGE);
            ExitCode::from(exit::OK)
        }
        Ok(Invocation::Version) => {
            print(io::stdout(), concat!("bh-ctl ", env!("CARGO_PKG_VERSION")));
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

/// A reader that went away, as `head` does, is no reason to fail.
fn print(mut to: impl Write, text: &str) {
    let _ = writeln!(to, "{text}");
}
