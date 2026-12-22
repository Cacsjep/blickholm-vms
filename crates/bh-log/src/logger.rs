//! The one logger of a process. It only joins the parts: the line, the file and stderr.

use std::fmt;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::file::LogFile;
use crate::line::build_line;
use crate::{Level, LogError};

const REPORT_EVERY: Duration = Duration::from_secs(60);

static LOGGER: OnceLock<Logger> = OnceLock::new();

pub struct Options {
    /// Where the files go; created when missing.
    pub folder: PathBuf,
    /// "management" gives `management.log`.
    pub file_stem: String,
    /// Lines above this level are dropped.
    pub level: Level,
    /// Also write every line to stderr, for a program run by hand.
    pub stderr: bool,
}

struct Logger {
    level: Level,
    stderr: bool,
    sink: Mutex<Sink>,
}

struct Sink {
    file: LogFile,
    reported: Option<Instant>,
}

impl Logger {
    fn open(options: Options) -> Result<Self, LogError> {
        let file = LogFile::open(options.folder, options.file_stem)?;
        Ok(Logger {
            level: options.level,
            stderr: options.stderr,
            sink: Mutex::new(Sink {
                file,
                reported: None,
            }),
        })
    }

    fn write(&self, level: Level, target: &str, text: fmt::Arguments<'_>) {
        if level > self.level {
            return;
        }
        // Built before the lock is taken: formatting runs code of the caller, which may log.
        let line = format_line(level, target, text);
        if self.stderr {
            to_stderr(&line);
        }
        let now = Instant::now();
        let mut sink = self.sink();
        let written = sink.file.write_line(&line, level <= Level::Warn, now);
        sink.report(written, now);
    }

    fn flush(&self) {
        let mut sink = self.sink();
        let flushed = sink.file.flush();
        sink.report(flushed, Instant::now());
    }

    /// Logging never stops because some thread died while it held the lock.
    fn sink(&self) -> MutexGuard<'_, Sink> {
        self.sink.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Sink {
    /// The caller of a macro gets no error; a failure is told on stderr, not too often.
    fn report(&mut self, result: io::Result<()>, now: Instant) {
        if let Err(error) = result
            && may_report(self.reported, now)
        {
            self.reported = Some(now);
            to_stderr(&format!(
                "The log file could not be written ({error}); check the disk and the log folder."
            ));
        }
    }
}

fn may_report(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= REPORT_EVERY)
}

fn format_line(level: Level, target: &str, text: fmt::Arguments<'_>) -> String {
    let mut sentence = String::new();
    // `format!` would panic if a `Display` of the caller returned an error.
    let _ = fmt::Write::write_fmt(&mut sentence, text);
    build_line(SystemTime::now(), level, target, &sentence)
}

/// `eprintln!` panics when stderr cannot be written, which a service may meet.
fn to_stderr(line: &str) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}

/// Starts the log file. Once per process; a second call is `Err(LogError::AlreadyStarted)`.
pub fn init(options: Options) -> Result<(), LogError> {
    if LOGGER.get().is_some() {
        return Err(LogError::AlreadyStarted);
    }
    let logger = Logger::open(options)?;
    LOGGER.set(logger).map_err(|_| LogError::AlreadyStarted)
}

/// Writes out what is buffered. Call it before the process ends.
pub fn flush() {
    if let Some(logger) = LOGGER.get() {
        logger.flush();
    }
}

/// What the macros call. Before `init` every line goes to stderr.
pub fn write(level: Level, target: &str, text: fmt::Arguments<'_>) {
    match LOGGER.get() {
        Some(logger) => logger.write(level, target, text),
        None => to_stderr(&format_line(level, target, text)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use super::*;

    /// A folder of one test, removed when the test ends, also when it fails.
    pub(crate) struct Folder(pub(crate) PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("bh-log-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn logger(folder: &Folder, level: Level) -> Logger {
        Logger::open(Options {
            folder: folder.0.join("made").join("when-missing"),
            file_stem: "management".to_owned(),
            level,
            stderr: false,
        })
        .unwrap()
    }

    fn content(folder: &Folder) -> String {
        fs::read_to_string(folder.0.join("made/when-missing/management.log")).unwrap()
    }

    #[test]
    fn drops_lines_above_the_level() {
        let folder = Folder::new("level");
        let logger = logger(&folder, Level::Warn);
        logger.write(Level::Error, "t", format_args!("one"));
        logger.write(Level::Warn, "t", format_args!("two"));
        logger.write(Level::Info, "t", format_args!("three"));
        logger.write(Level::Debug, "t", format_args!("four"));
        let content = content(&folder);
        assert_eq!(content.lines().count(), 2, "{content}");
        assert!(content.contains("ERROR t  one\n"));
        assert!(content.contains("WARN  t  two\n"));
    }

    #[test]
    fn writes_on_after_a_thread_died_with_the_lock() {
        let folder = Folder::new("poison");
        let logger = logger(&folder, Level::Info);
        std::thread::scope(|scope| {
            let died = scope
                .spawn(|| {
                    let _held = logger.sink.lock().unwrap();
                    panic!("on purpose");
                })
                .join();
            assert!(died.is_err());
        });
        assert!(logger.sink.is_poisoned());
        logger.write(Level::Info, "t", format_args!("still here"));
        logger.flush();
        assert!(content(&folder).contains("still here"));
    }

    #[test]
    fn reports_a_failure_once_a_minute_at_most() {
        let start = Instant::now();
        assert!(may_report(None, start));
        assert!(!may_report(Some(start), start + Duration::from_secs(59)));
        assert!(may_report(Some(start), start + REPORT_EVERY));
    }
}
