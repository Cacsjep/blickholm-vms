//! The program of the worker: it only wires.

use std::io::{self, BufReader, BufWriter};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut input = BufReader::with_capacity(64 * 1024, io::stdin().lock());
    let mut output = BufWriter::new(io::stdout().lock());
    match bh_worker::run(&mut input, &mut output) {
        Ok(()) => ExitCode::SUCCESS,
        // The recording server is gone, or speaks another form: it starts a new one.
        Err(_) => ExitCode::FAILURE,
    }
}
