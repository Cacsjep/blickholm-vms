//! Log lines and log files for every service of Blickholm VMS: one event is one line, written
//! to a file that is rotated by size, and secrets in text from outside can be blanked first.
//! It may use the standard library only, no other crate of ours and no outside crate.
//!
//! A program calls [`init`] once, logs with [`error!`], [`warn!`], [`info!`] and [`debug!`],
//! and calls [`flush`] before it ends. Before [`init`] every line goes to stderr.

mod error;
mod file;
mod level;
mod line;
mod logger;
mod scrub;
mod time;

pub use error::LogError;
pub use level::Level;
pub use logger::{Options, flush, init, write};
pub use scrub::scrub;

/// Logs a line of level `Error`; the arguments are those of `format!`.
#[macro_export]
macro_rules! error {
    ($($arg:tt)+) => {
        $crate::write(
            $crate::Level::Error,
            ::core::module_path!(),
            ::core::format_args!($($arg)+),
        )
    };
}

/// Logs a line of level `Warn`; the arguments are those of `format!`.
#[macro_export]
macro_rules! warn {
    ($($arg:tt)+) => {
        $crate::write(
            $crate::Level::Warn,
            ::core::module_path!(),
            ::core::format_args!($($arg)+),
        )
    };
}

/// Logs a line of level `Info`; the arguments are those of `format!`.
#[macro_export]
macro_rules! info {
    ($($arg:tt)+) => {
        $crate::write(
            $crate::Level::Info,
            ::core::module_path!(),
            ::core::format_args!($($arg)+),
        )
    };
}

/// Logs a line of level `Debug`; the arguments are those of `format!`.
#[macro_export]
macro_rules! debug {
    ($($arg:tt)+) => {
        $crate::write(
            $crate::Level::Debug,
            ::core::module_path!(),
            ::core::format_args!($($arg)+),
        )
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_macros_work_before_init() {
        let reason = "not found";
        crate::error!("could not open {}: {reason}", "a.txt");
        crate::warn!("warn {}", 1);
        crate::info!("info");
        crate::debug!("debug {reason:?}");
        crate::flush();
    }
}
