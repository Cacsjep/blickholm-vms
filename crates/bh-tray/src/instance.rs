//! One tray app for each service and user. The first one holds a lock file, which the system frees
//! however the process ends. A later one leaves a file that asks for the window, and ends.
//!
//! Files do this alike on both systems, and also between a tray app with administrator rights and
//! one without, where a named event of Windows would be refused.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// How often the first instance looks whether another one asks for the window.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const RETRY_EVERY: Duration = Duration::from_millis(100);

pub(crate) enum Start {
    First(Instance),
    /// Another one runs and has been told to show its window.
    Told,
}

/// While it lives, no other instance runs.
pub(crate) struct Instance {
    _lock: File,
    request: PathBuf,
}

/// Becomes the first instance, or tells the one there is. `patience` is how long to wait for one
/// that is about to end.
pub(crate) fn start(folder: &Path, service: &str, patience: Duration) -> io::Result<Start> {
    fs::create_dir_all(folder)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(format!("tray-{service}.lock")))?;
    let request = folder.join(format!("tray-{service}.show"));
    let began = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if began.elapsed() < patience => {
                thread::sleep(RETRY_EVERY);
            }
            Err(TryLockError::WouldBlock) => {
                File::create(&request)?;
                return Ok(Start::Told);
            }
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    let instance = Instance {
        _lock: lock,
        request,
    };
    // One that nobody answered any more.
    instance.is_asked_to_show();
    Ok(Start::First(instance))
}

impl Instance {
    /// Whether another one asked for the window since the last call.
    fn is_asked_to_show(&self) -> bool {
        fs::remove_file(&self.request).is_ok()
    }

    /// Calls `show` whenever another instance asks for the window, until the process ends.
    pub(crate) fn listen(self, show: impl Fn() + Send + 'static) -> io::Result<()> {
        thread::Builder::new()
            .name("instance".to_owned())
            .spawn(move || {
                loop {
                    if self.is_asked_to_show() {
                        show();
                    }
                    thread::sleep(LOOK_EVERY);
                }
            })
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_one_asks_the_first_for_its_window() {
        let folder = std::env::temp_dir().join(format!("bh-tray-instance-{}", std::process::id()));
        let start = |service| start(&folder, service, Duration::ZERO).unwrap();
        let Start::First(first) = start("management") else {
            panic!("the first one was told to end");
        };
        assert!(!first.is_asked_to_show());
        assert!(matches!(start("management"), Start::Told));
        assert!(first.is_asked_to_show());
        assert!(!first.is_asked_to_show());
        assert!(matches!(start("recording"), Start::First(_)));

        drop(first);
        assert!(matches!(start("management"), Start::First(_)));
        fs::remove_dir_all(&folder).unwrap();
    }
}
