//! The checks and helpers of this repository, started with `cargo xtask <command>`: the budgets,
//! layers and guide rules of `AGENTS.md`, the map of the crates, their build times, and the tests
//! that need Postgres. Standard library only, so it runs the same on Windows and Linux.
//!
//! The rules are plain functions over plain values in `rules`; `tree`, `workspace` and `cargo`
//! touch the disk and start programs.

mod cargo;
mod check;
mod finding;
mod json;
mod manifest;
mod map;
mod rules;
mod test_db;
#[cfg(test)]
mod testing;
mod timing;
mod toml;
mod tree;
mod workspace;

use std::process::ExitCode;

const HELP: &str = "\
Usage: cargo xtask <command>

  check             budgets, layers, the guide, files that never belong in the tree
  map               every crate and what it is for
  timing [--write]  how long check and test take per crate; --write keeps it in docs/agents/timing.md
  test-db           the tests that need Postgres (its address in BH_TEST_DB)
  help              this list
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Help,
    Check,
    Map,
    Timing { write: bool },
    TestDb,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let Some(request) = parse(&args) else {
        eprintln!("xtask does not know `{}`.\n", args.join(" "));
        eprint!("{HELP}");
        return ExitCode::from(2);
    };
    match execute(request) {
        Ok(code) => code,
        Err(text) => {
            eprintln!("{text}");
            ExitCode::FAILURE
        }
    }
}

/// What the arguments ask for; `None` when they are not a command.
fn parse(args: &[String]) -> Option<Request> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => Some(Request::Help),
        ["check"] => Some(Request::Check),
        ["map"] => Some(Request::Map),
        ["timing"] => Some(Request::Timing { write: false }),
        ["timing", "--write"] => Some(Request::Timing { write: true }),
        ["test-db"] => Some(Request::TestDb),
        _ => None,
    }
}

fn execute(request: Request) -> Result<ExitCode, String> {
    if request == Request::Help {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    let root = workspace::find_root()?;
    match request {
        Request::Help => Ok(ExitCode::SUCCESS),
        Request::Check => check::run(&root),
        Request::Map => map::run(&root),
        Request::Timing { write } => timing::run(&root, write),
        Request::TestDb => test_db::run(&root),
    }
}

#[cfg(test)]
mod tests {
    use super::{Request, parse};

    fn request(line: &str) -> Option<Request> {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        parse(&args)
    }

    #[test]
    fn every_command_is_known() {
        assert_eq!(request(""), Some(Request::Help));
        assert_eq!(request("help"), Some(Request::Help));
        assert_eq!(request("check"), Some(Request::Check));
        assert_eq!(request("map"), Some(Request::Map));
        assert_eq!(request("timing"), Some(Request::Timing { write: false }));
        assert_eq!(
            request("timing --write"),
            Some(Request::Timing { write: true })
        );
        assert_eq!(request("test-db"), Some(Request::TestDb));
    }

    #[test]
    fn anything_else_is_refused() {
        assert_eq!(request("chekc"), None);
        assert_eq!(request("check --fix"), None);
        assert_eq!(request("timing --wirte"), None);
    }
}
