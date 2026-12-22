//! The log file: appended to through a buffer, and rotated by size.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::LogError;

const LIMIT: u64 = 10 * 1024 * 1024;
const OLD_FILES: usize = 5;
const FLUSH_AFTER: Duration = Duration::from_secs(1);

pub(crate) struct LogFile {
    folder: PathBuf,
    stem: String,
    /// `None` after a rotation that could not open the new file; the next line tries again.
    writer: Option<BufWriter<File>>,
    size: u64,
    limit: u64,
    flushed: Instant,
}

impl LogFile {
    pub(crate) fn open(folder: PathBuf, stem: String) -> Result<Self, LogError> {
        if let Err(source) = fs::create_dir_all(&folder) {
            return Err(LogError::Folder {
                path: folder,
                source,
            });
        }
        let mut log = LogFile {
            folder,
            stem,
            writer: None,
            size: 0,
            limit: LIMIT,
            flushed: Instant::now(),
        };
        match log.reopen() {
            Ok(()) => Ok(log),
            Err(source) => Err(LogError::Open {
                path: log.current(),
                source,
            }),
        }
    }

    /// Appends one line. An `urgent` line is on its way to the disk when this returns.
    pub(crate) fn write_line(&mut self, line: &str, urgent: bool, now: Instant) -> io::Result<()> {
        if self.writer.is_none() {
            fs::create_dir_all(&self.folder)?;
            self.reopen()?;
        }
        if let Some(writer) = self.writer.as_mut() {
            writeln!(writer, "{line}")?;
            self.size = self.size.saturating_add(line.len() as u64 + 1);
        }
        if must_flush(urgent, now.saturating_duration_since(self.flushed)) {
            self.flush()?;
            self.flushed = now;
        }
        if must_rotate(self.size, self.limit) {
            self.rotate()?;
        }
        Ok(())
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        match self.writer.as_mut() {
            Some(writer) => writer.flush(),
            None => Ok(()),
        }
    }

    fn current(&self) -> PathBuf {
        self.folder.join(format!("{}.log", self.stem))
    }

    fn old(&self, number: usize) -> PathBuf {
        self.folder.join(format!("{}.{number}.log", self.stem))
    }

    fn reopen(&mut self) -> io::Result<()> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.current())?;
        self.size = file.metadata()?.len();
        self.writer = Some(BufWriter::new(file));
        Ok(())
    }

    /// When a rename fails, the current file is opened again and lines go on into it.
    fn rotate(&mut self) -> io::Result<()> {
        self.flush()?;
        self.writer = None;
        let moved = self.move_away();
        self.reopen()?;
        moved
    }

    fn move_away(&self) -> io::Result<()> {
        let taken: [bool; OLD_FILES] = std::array::from_fn(|index| self.old(index + 1).exists());
        let plan = plan_shift(taken);
        if plan.remove_last {
            fs::remove_file(self.old(OLD_FILES))?;
        }
        for number in (1..plan.first_free).rev() {
            fs::rename(self.old(number), self.old(number + 1))?;
        }
        fs::rename(self.current(), self.old(1))
    }
}

fn must_rotate(size: u64, limit: u64) -> bool {
    size > limit
}

fn must_flush(urgent: bool, since_last: Duration) -> bool {
    urgent || since_last >= FLUSH_AFTER
}

#[derive(Debug, PartialEq, Eq)]
struct Shift {
    /// Every number is taken, so the oldest file goes.
    remove_last: bool,
    /// The files below this number move up by one.
    first_free: usize,
}

/// Only the files up to the first free number move. So a rotation that keeps failing at the
/// last step (the current file is held by another program) does not push the old files out
/// one by one.
fn plan_shift(taken: [bool; OLD_FILES]) -> Shift {
    match taken.iter().position(|taken| !taken) {
        Some(index) => Shift {
            remove_last: false,
            first_free: index + 1,
        },
        None => Shift {
            remove_last: true,
            first_free: OLD_FILES,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logger::tests::Folder;

    fn open(folder: &Folder) -> LogFile {
        LogFile::open(folder.0.clone(), "test".to_owned()).unwrap()
    }

    fn read(folder: &Folder, name: &str) -> String {
        fs::read_to_string(folder.0.join(name)).unwrap()
    }

    #[test]
    fn rotates_only_past_the_limit() {
        assert!(!must_rotate(LIMIT, LIMIT));
        assert!(must_rotate(LIMIT + 1, LIMIT));
    }

    #[test]
    fn flushes_when_urgent_or_after_a_second() {
        assert!(must_flush(true, Duration::ZERO));
        assert!(!must_flush(false, Duration::from_millis(999)));
        assert!(must_flush(false, Duration::from_secs(1)));
    }

    #[test]
    fn shifts_up_to_the_first_free_number() {
        let plan = |taken| {
            let shift = plan_shift(taken);
            (shift.remove_last, shift.first_free)
        };
        assert_eq!(plan([false; 5]), (false, 1));
        assert_eq!(plan([true, true, false, false, false]), (false, 3));
        assert_eq!(plan([false, true, true, true, true]), (false, 1));
        assert_eq!(plan([true; 5]), (true, 5));
    }

    #[test]
    fn a_quiet_line_waits_in_the_buffer() {
        let folder = Folder::new("buffer");
        let mut log = open(&folder);
        let start = log.flushed;
        log.write_line("quiet", false, start).unwrap();
        assert_eq!(read(&folder, "test.log"), "");
        log.write_line("loud", true, start).unwrap();
        assert_eq!(read(&folder, "test.log"), "quiet\nloud\n");
        log.write_line("later", false, start + FLUSH_AFTER).unwrap();
        assert_eq!(read(&folder, "test.log"), "quiet\nloud\nlater\n");
        log.write_line("last", false, start + FLUSH_AFTER).unwrap();
        log.flush().unwrap();
        assert_eq!(read(&folder, "test.log"), "quiet\nloud\nlater\nlast\n");
    }

    #[test]
    fn appends_and_counts_what_is_already_there() {
        let folder = Folder::new("append");
        let mut log = open(&folder);
        log.write_line("first", true, Instant::now()).unwrap();
        drop(log);
        let mut log = open(&folder);
        assert_eq!(log.size, 6);
        log.write_line("second", true, Instant::now()).unwrap();
        assert_eq!(read(&folder, "test.log"), "first\nsecond\n");
    }

    #[test]
    fn keeps_five_old_files() {
        let folder = Folder::new("rotate");
        let mut log = open(&folder);
        log.limit = 1;
        for number in 0..7 {
            log.write_line(&format!("line {number}"), false, Instant::now())
                .unwrap();
        }
        assert_eq!(read(&folder, "test.log"), "");
        for (old, line) in [(1, 6), (2, 5), (3, 4), (4, 3), (5, 2)] {
            assert_eq!(
                read(&folder, &format!("test.{old}.log")),
                format!("line {line}\n")
            );
        }
        assert!(!folder.0.join("test.6.log").exists());
    }
}
