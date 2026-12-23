//! Starts a worker program, and what differs for that between Windows and Linux.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// A worker that runs.
pub(crate) struct Launched {
    /// Its standard input.
    pub input: Box<dyn Write + Send>,
    /// Its standard output.
    pub output: Box<dyn Read + Send>,
    pub process: Box<dyn Process>,
}

pub(crate) trait Process {
    /// How it ended; `None` while it runs.
    fn ended(&mut self) -> Option<String>;

    /// Ends it at once and waits for that.
    fn kill(&mut self);
}

pub(crate) type Launch = Box<dyn Fn() -> io::Result<Launched> + Send>;

pub(crate) fn program(path: PathBuf) -> Launch {
    Box::new(move || {
        let mut command = Command::new(&path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // FFmpeg writes a line for each broken frame there. How it ended says the exit code.
            .stderr(Stdio::null());
        system::prepare(&mut command);
        let mut child = command.spawn()?;
        let pipe = || io::Error::other("it has no pipes");
        let input = child.stdin.take().ok_or_else(pipe)?;
        let output = child.stdout.take().ok_or_else(pipe)?;
        Ok(Launched {
            input: Box::new(input),
            output: Box::new(output),
            process: Box::new(Running(child)),
        })
    })
}

struct Running(Child);

impl Process for Running {
    fn ended(&mut self) -> Option<String> {
        match self.0.try_wait() {
            Ok(status) => status.map(|status| status.to_string()),
            Err(error) => Some(error.to_string()),
        }
    }

    fn kill(&mut self) {
        // An error says that it has ended already.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(windows)]
mod system {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    /// `CREATE_NO_WINDOW` and `BELOW_NORMAL_PRIORITY_CLASS` of `winbase.h`.
    const FLAGS: u32 = 0x0800_0000 | 0x0000_4000;

    /// No window opens, and recording goes before analysis.
    pub fn prepare(command: &mut Command) {
        command.creation_flags(FLAGS);
    }
}

#[cfg(not(windows))]
mod system {
    use std::process::Command;

    /// The standard library cannot give another priority.
    pub fn prepare(_command: &mut Command) {}
}
