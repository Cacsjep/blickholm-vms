//! The program of the recording server: it only wires.

use std::process::ExitCode;

use bh_model::service::ServiceKind;
use bh_node::Program;

fn main() -> ExitCode {
    let program = Program {
        kind: ServiceKind::Recording,
        version: env!("CARGO_PKG_VERSION"),
    };
    bh_node::run(program, bh_recording::features)
}
