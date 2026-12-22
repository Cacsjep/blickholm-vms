//! A service from the call in its `main` to its end.

use std::io::Write;
use std::process::ExitCode;

use bh_config::Places;
use bh_http::LocalName;
use bh_log::{Level, Options};
use bh_model::error::ApiError;
use bh_model::service::ServiceKind;
use bh_service::{Mode, Spec, Stop};

use crate::node::Node;
use crate::port;
use crate::serve::{Ending, serve_on};
use crate::service::Service;

/// Which program this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Program {
    pub kind: ServiceKind,
    /// `env!("CARGO_PKG_VERSION")` of the program.
    pub version: &'static str,
}

/// The short name of a service: of its local channel, its folder and its log file.
pub fn service_name(kind: ServiceKind) -> &'static str {
    match kind {
        ServiceKind::Management => "management",
        ServiceKind::Recording => "recording",
    }
}

/// The names of a service at the service manager, which the installers use too.
pub fn spec(kind: ServiceKind) -> Spec {
    match kind {
        ServiceKind::Management => Spec {
            name: "BlickholmManagement",
            display: "Blickholm VMS Management Server",
        },
        ServiceKind::Recording => Spec {
            name: "BlickholmRecording",
            display: "Blickholm VMS Recording Server",
        },
    }
}

/// Runs a service to its end; `main` returns what this returns.
///
/// `features` gives the routes and the background work of the service. It is called once, when
/// settings and certificate are in order, and must not wait: what can take time or fail,
/// such as reaching the database, is background work that says in [`Node::health`] how it goes.
/// So the tray app can ask a service what is wrong with it, also when the port could not be
/// opened: then only the local channel is served and the health part `listener` says why.
///
/// A service that fails ends the process itself, see [`bh_service::run`].
pub fn run<F>(program: Program, features: F) -> ExitCode
where
    F: FnOnce(&Node) -> Service + Send + 'static,
{
    let by_manager = std::env::args_os().any(|argument| argument == "--service");
    let mode = if by_manager {
        Mode::Service
    } else {
        Mode::Console
    };
    let places = bh_config::places(program.kind);
    let log = bh_log::init(Options {
        folder: places.log_folder.clone(),
        file_stem: service_name(program.kind).to_owned(),
        level: Level::Info,
        stderr: !by_manager,
    });
    let outcome = bh_service::run(spec(program.kind), mode, move |stop: Stop| async move {
        // Told only here: the Windows service manager waits for a service that reports to it.
        log.map_err(|problem| problem.to_string())?;
        match live(program, places, stop, features).await {
            Ok(Ending::Stopped) => Ok(()),
            Ok(Ending::Restart) => bh_service::exit_for_restart(),
            Err(problem) => Err(problem.error),
        }
    });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            bh_log::error!("{problem}");
            bh_log::flush();
            if by_manager {
                // The log is not on stderr then, and a person may have typed `--service`.
                let _ = writeln!(std::io::stderr(), "{problem}");
            }
            ExitCode::FAILURE
        }
    }
}

async fn live<F>(
    program: Program,
    places: Places,
    stop: Stop,
    features: F,
) -> Result<Ending, ApiError>
where
    F: FnOnce(&Node) -> Service + Send + 'static,
{
    bh_log::info!(
        "{} {} starts with the settings file {}.",
        spec(program.kind).display,
        program.version,
        places.settings_file.display()
    );
    let node = Node::open(program, places, stop)?;
    let listener = port::bind(node.port()).await;
    let service = features(&node);
    let local = LocalName::for_service(service_name(program.kind));
    serve_on(&node, service, listener, &local).await
}
