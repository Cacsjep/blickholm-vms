//! The tray app of every Blickholm service, `bh-tray --service management|recording`: an icon that
//! shows how the service is, and a small window with the product's own page, which talks to the
//! service over its local channel. With `--open-web` it only opens the web page of the management
//! server in the browser. It may use `tao`, `tray-icon` and `wry` (no other crate names
//! them), `tokio`, `serde`, `serde_json`, `windows-sys` and our crates except `bh-db`.
//!
//! The window system runs on the main thread (`app`, `tray`, `window`). Calls to the service, files
//! and dialogs run on the threads of a small runtime. What the page may ask for is in `protocol`
//! and `actions`. What differs between the systems is in `windows.rs` and `unix.rs`, behind
//! functions with the same names. What a person reads outside the page is in `texts`.

mod actions;
mod app;
mod arguments;
mod files;
mod icon;
mod instance;
mod mark;
mod page;
mod place;
mod protocol;
mod state;
mod texts;
mod tray;
#[cfg(unix)]
mod unix;
mod watch;
mod window;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use crate::unix as system;
#[cfg(windows)]
use crate::windows as system;

use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

use bh_log::{Level, Options};
use bh_node::service_name;

use crate::arguments::{Arguments, OPEN_WEB};
use crate::instance::Start;
use crate::texts::{Language, Message, Texts, key};

/// How long a tray app that was started to replace another one waits for it to end.
const TAKE_OVER_LIMIT: Duration = Duration::from_secs(10);

/// Runs the tray app to its end; `main` returns what this returns.
pub fn run() -> ExitCode {
    let given: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    // Another program may have started this one and wait for it: a message box would hold it up.
    if given.iter().any(|argument| argument == OPEN_WEB) {
        return open_web(given);
    }
    match Arguments::parse(given).and_then(start) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            let language = Language::current(system::user_folder().as_deref());
            let texts = Texts::load(&files::web_folder(), language);
            bh_log::error!("{}", texts.in_english().say(&message));
            bh_log::flush();
            system::show_error(&texts.say(&message));
            ExitCode::FAILURE
        }
    }
}

/// Opens the web page and ends, whether or not a tray app runs. An error goes to standard error.
fn open_web(given: Vec<String>) -> ExitCode {
    let texts = || {
        let language = Language::current(system::user_folder().as_deref());
        Texts::load(&files::web_folder(), language)
    };
    let sentence = match Arguments::parse(given) {
        Ok(arguments) => match page::open_and_end(arguments.service) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(refusal) => texts().cause("error", &refusal.error),
        },
        Err(message) => texts().say(&message),
    };
    // Nobody may listen there, which is no reason to panic.
    let _ = writeln!(std::io::stderr(), "{sentence}");
    ExitCode::FAILURE
}

fn start(arguments: Arguments) -> Result<(), Message> {
    let service = service_name(arguments.service);
    let folder = system::user_folder().ok_or_else(|| Message::new(key::NO_USER_FOLDER))?;
    let patience = if arguments.show {
        TAKE_OVER_LIMIT
    } else {
        Duration::ZERO
    };
    let runtime_folder = system::runtime_folder().unwrap_or_else(|| folder.clone());
    let instance = match instance::start(&runtime_folder, service, patience) {
        Ok(Start::First(instance)) => instance,
        // The other one shows its window now.
        Ok(Start::Told) => return Ok(()),
        Err(problem) => {
            return Err(Message::new(key::NO_LOCK)
                .with("folder", runtime_folder.display())
                .with("reason", problem));
        }
    };
    // Only the first instance writes the log file. Without one the lines go to stderr.
    if let Err(problem) = bh_log::init(Options {
        folder: folder.join("log"),
        file_stem: format!("tray-{service}"),
        level: Level::Info,
        stderr: cfg!(debug_assertions),
    }) {
        bh_log::warn!("The tray app runs without a log file: {problem}");
    }
    app::run(arguments, folder, instance)
}
