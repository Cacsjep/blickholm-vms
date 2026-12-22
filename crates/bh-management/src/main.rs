//! The program of the management server. Everything it does is in the library.

use std::process::ExitCode;

use bh_model::service::ServiceKind;
use bh_node::{Program, run};

fn main() -> ExitCode {
    let program = Program {
        kind: ServiceKind::Management,
        version: env!("CARGO_PKG_VERSION"),
    };
    run(program, bh_management::features)
}
