//! Running another program: with a time limit, with an end to what is kept of its output, and
//! without its secrets in the log.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bh_model::error::ApiError;

use crate::{error, platform};

/// Of each of the two outputs; what comes after is read and dropped.
const MOST_OUTPUT: usize = 64 * 1024;
const MOST_LOG_LINES: usize = 100;
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// How long the outputs may stay open after the program ended, held by a program it started.
const REST_OF_OUTPUT: Duration = Duration::from_secs(2);

/// A program to run. It has no `Debug`, because of the secrets. The arguments must hold none:
/// every user of the computer can read them.
#[derive(Clone)]
pub(crate) struct Call {
    program: PathBuf,
    args: Vec<OsString>,
    env: Vec<(&'static str, String)>,
    input: String,
    limit: Duration,
    secrets: Vec<String>,
}

pub(crate) struct Output {
    /// None when a signal ended it.
    pub(crate) code: Option<i32>,
    pub(crate) text: String,
    errors: String,
}

impl Call {
    pub(crate) fn new(program: impl Into<PathBuf>, limit: Duration) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            input: String::new(),
            limit,
            secrets: Vec::new(),
        }
    }

    pub(crate) fn args<A: Into<OsString>>(mut self, args: impl IntoIterator<Item = A>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// What the program reads from its standard input.
    pub(crate) fn input(mut self, input: String) -> Self {
        self.input = input;
        self
    }

    /// Something the log and the errors must not show.
    pub(crate) fn secret(mut self, secret: &str) -> Self {
        self.secrets.push(secret.to_owned());
        self
    }

    /// Runs it to its end. A failure of the program itself is in [`Output::code`].
    pub(crate) fn run(self) -> Result<Output, ApiError> {
        let name = name_of(&self.program);
        bh_log::info!("Runs {}.", self.shown());
        let mut command = Command::new(&self.program);
        command
            .args(&self.args)
            .env("LC_ALL", "C")
            // One every account may enter: psql runs as another one on Linux.
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Settings somebody made for another Postgres.
        for (variable, _) in std::env::vars_os() {
            if variable.to_string_lossy().starts_with("PG") {
                command.env_remove(variable);
            }
        }
        command.envs(self.env.iter().map(|(name, value)| (name, value)));
        let mut child = command
            .spawn()
            .map_err(|reason| error::program_not_started(&name, reason))?;
        let text = child.stdout.take().map(Gathered::of);
        let errors = child.stderr.take().map(Gathered::of);
        if let Some(mut stdin) = child.stdin.take() {
            // A program that ended without reading says why in its output.
            let _ = stdin.write_all(self.input.as_bytes());
        }
        let ended = wait(&mut child, self.limit);
        let read = |from: Option<Gathered>| {
            let text = from.map(Gathered::text).unwrap_or_default();
            hide(&text, &self.secrets)
        };
        let (text, errors) = (read(text), read(errors));
        for line in text.lines().chain(errors.lines()).take(MOST_LOG_LINES) {
            bh_log::info!("{name}: {line}");
        }
        let Some(code) = ended else {
            return Err(error::program_timed_out(&name, self.limit.as_secs()));
        };
        bh_log::info!("{name} ended with {code:?}.");
        Ok(Output { code, text, errors })
    }

    /// Runs it, and takes any exit code but 0 as a failure, which `refused` makes of the reason.
    pub(crate) fn checked(
        self,
        refused: impl FnOnce(String) -> ApiError,
    ) -> Result<Output, ApiError> {
        let output = self.run()?;
        if output.code == Some(0) {
            Ok(output)
        } else {
            Err(refused(output.reason()))
        }
    }

    fn shown(&self) -> String {
        let mut line = self.program.display().to_string();
        for argument in &self.args {
            line.push(' ');
            line.push_str(&argument.to_string_lossy());
        }
        hide(&line, &self.secrets)
    }
}

// Only the psql of Windows gets its password in this way.
#[cfg(any(windows, test))]
impl Call {
    /// A secret in the environment of the program, where only its own account can read it.
    pub(crate) fn secret_env(mut self, name: &'static str, value: &str) -> Self {
        self.env.push((name, value.to_owned()));
        self.secret(value)
    }
}

impl Output {
    /// The last thing it said, which is where programs say why they failed.
    pub(crate) fn reason(&self) -> String {
        let last = |text: &str| -> Option<String> {
            text.lines()
                .map(str::trim)
                .rfind(|line| !line.is_empty())
                .map(|line| line.trim_end_matches('.').chars().take(200).collect())
        };
        last(&self.errors)
            .or_else(|| last(&self.text))
            .unwrap_or_else(|| match self.code {
                Some(code) => format!("exit code {code}"),
                None => "it was ended by the system".to_owned(),
            })
    }
}

/// The exit code, or `None` when the time was over and the program was ended.
fn wait(child: &mut Child, limit: Duration) -> Option<Option<i32>> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.code()),
            Ok(None) if start.elapsed() < limit => thread::sleep(LOOK_EVERY),
            _ => {
                platform::end(child);
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// An output while it is read. The thread ends with the output, at the latest with the process.
struct Gathered {
    bytes: Arc<Mutex<Vec<u8>>>,
    end: mpsc::Receiver<()>,
}

impl Gathered {
    fn of(mut output: impl Read + Send + 'static) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let (open, end) = mpsc::channel::<()>();
        let kept = Arc::clone(&bytes);
        thread::spawn(move || {
            // Dropped at the end of the output, which is what the receiver waits for.
            let _open = open;
            let mut part = [0; 4096];
            while let Ok(read) = output.read(&mut part) {
                if read == 0 {
                    break;
                }
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                let room = MOST_OUTPUT.saturating_sub(kept.len());
                kept.extend(part.iter().take(read.min(room)));
            }
        });
        Self { bytes, end }
    }

    fn text(self) -> String {
        let _ = self.end.recv_timeout(REST_OF_OUTPUT);
        let bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

fn hide(text: &str, secrets: &[String]) -> String {
    let mut text = text.to_owned();
    for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
        text = text.replace(secret.as_str(), "***");
    }
    bh_log::scrub(&text)
}

fn name_of(program: &Path) -> String {
    program
        .file_stem()
        .unwrap_or(program.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shell that runs one line.
    fn shell(line: &str, limit: Duration) -> Call {
        if cfg!(windows) {
            Call::new("cmd.exe", limit).args(["/c", line])
        } else {
            Call::new("sh", limit).args(["-c", line])
        }
    }

    const LIMIT: Duration = Duration::from_secs(20);

    #[test]
    fn output_and_exit_code_are_returned_without_the_secret() {
        let line = if cfg!(windows) {
            "echo one %BH_SETUP_TEST%& echo two 1>&2& exit 3"
        } else {
            "echo one $BH_SETUP_TEST; echo two 1>&2; exit 3"
        };
        let call = shell(line, LIMIT).secret_env("BH_SETUP_TEST", "hunter2");
        let output = call.clone().run().unwrap();
        assert_eq!(output.code, Some(3));
        assert_eq!(output.text.trim(), "one ***");
        assert_eq!(output.reason(), "two");
        let failure = call.checked(error::sql_failed).err().unwrap();
        assert_eq!(failure.values["reason"], "two");
    }

    #[test]
    fn a_program_that_takes_too_long_is_ended() {
        let line = if cfg!(windows) {
            "ping -n 60 127.0.0.1"
        } else {
            "sleep 60"
        };
        let start = Instant::now();
        let limit = Duration::from_millis(200);
        let failure = shell(line, limit).run().err().unwrap();
        assert_eq!(failure.code, "setup.program_timed_out");
        assert!(start.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_program_that_is_not_there_is_named() {
        let failure = Call::new("bh-no-such-program", LIMIT).run().err().unwrap();
        assert_eq!(failure.code, "setup.program_not_started");
        assert_eq!(failure.values["program"], "bh-no-such-program");
    }

    #[test]
    fn a_silent_failure_gives_its_exit_code() {
        let output = Output {
            code: Some(5),
            text: "\n".to_owned(),
            errors: String::new(),
        };
        assert_eq!(output.reason(), "exit code 5");
    }

    #[test]
    fn secrets_are_hidden_everywhere() {
        let secrets = ["abc".to_owned(), String::new()];
        assert_eq!(
            hide("abc xabcx password=q", &secrets),
            "*** x***x password=***"
        );
    }
}
