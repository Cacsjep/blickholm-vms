//! A camera that does not exist, for tests of the whole chain without a real one. It speaks RTSP on
//! 127.0.0.1, wants a digest login and sends a real H.264 stream that every decoder takes. For
//! tests only: no installer brings it. It may use `bh-driver`, `bh-fake-camera`, `bh-rtp` and
//! `tokio`.
//!
//! `bh-sim-device --login user:password [--port 5540] [--motion-every 5]`
//!
//! The first line it prints is `port <n>`; the stream is at [`PATH`]. It ends on Ctrl+C and when
//! its standard input closes, so it never outlives the test that started it.

mod film;
mod options;
#[cfg(test)]
mod tests;

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;

use bh_fake_camera::{Camera, Own, Script};
use tokio::sync::oneshot;

pub use film::{HEIGHT, WIDTH};
pub use options::Options;

pub const PATH: &str = "/live";

const SCRIPT: Script = Script {
    challenge: Some("Digest realm=\"simulated camera\", nonce=\"5d3a90c1\""),
    paths: &[PATH],
    ..Script::USUAL
};

pub fn main() -> ExitCode {
    let options = match Options::read(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(why) => {
            eprintln!("{why}\n{}", options::USAGE);
            return ExitCode::from(2);
        }
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    match runtime.and_then(|runtime| runtime.block_on(run(options))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("The simulated camera did not start: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(options: Options) -> io::Result<()> {
    let camera = start(options).await?;
    let mut out = io::stdout();
    writeln!(out, "port {}", camera.port)?;
    out.flush()?;
    tokio::select! {
        pressed = tokio::signal::ctrl_c() => pressed,
        _ = input_closed() => Ok(()),
    }
}

/// It listens until it is dropped.
pub async fn start(options: Options) -> io::Result<Camera> {
    let own = Own {
        login: options.login,
        pictures: Arc::new(film::Film::new(options.motion_every)),
    };
    Camera::open(options.port, SCRIPT, own).await
}

/// A thread of its own, because a read of standard input cannot be broken off. It ends with the
/// program.
fn input_closed() -> oneshot::Receiver<()> {
    let (closed, waits) = oneshot::channel();
    std::thread::spawn(move || {
        // An input that cannot be read is as good as closed.
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        let _ = closed.send(());
    });
    waits
}
