//! What the management server and the recording server have in common: start and end of the
//! service, its settings, certificate and log, how it is ([`Health`]), and the routes the tray
//! app asks every service for. It may use `serde`, `tokio` and our crates of layer 0 to 2 except
//! `bh-db`; what only one of the services does belongs into that service. [`testing`] is for the
//! tests of this crate and of the services, not for a program.
//!
//! The `main` of a service only calls [`run`]. Each feature of the service is a module that adds
//! its routes and its background work:
//!
//! ```no_run
//! use bh_http::{Access, Method, Request, Response};
//! use bh_model::service::ServiceKind;
//! use bh_node::{Node, Program, Service, run};
//!
//! async fn hello(node: Node, _: Request) -> Response {
//!     Response::json(node.version())
//! }
//!
//! fn main() -> std::process::ExitCode {
//!     let program = Program {
//!         kind: ServiceKind::Management,
//!         version: env!("CARGO_PKG_VERSION"),
//!     };
//!     run(program, |node: &Node| {
//!         let mut service = Service::new();
//!         let handler = node.handler(hello);
//!         service
//!             .routes()
//!             .route(Method::Get, "/api/hello", Access::Open, "Says hello.", handler);
//!         let stop = node.stop().clone();
//!         service.work("greeter", async move { stop.wait().await });
//!         service
//!     })
//! }
//! ```

mod certificate;
mod clock;
mod health;
mod host;
mod node;
mod port;
mod program;
mod routes;
mod serve;
mod service;
mod settings;
pub mod testing;

pub use health::{Activity, Health, Part, PartState};
pub use node::Node;
pub use program::{Program, run, service_name, spec};
pub use routes::certificate::{CertificateFile, CertificateView};
pub use routes::log::{LogPlace, LogTail};
pub use routes::restart::Restarting;
pub use routes::settings::{DatabaseView, ManagementView, PortChange, RoleChange, SettingsView};
pub use routes::status::Status;
pub use serve::{Ending, serve};
pub use service::Service;
pub use settings::{Change, settings_refused};
