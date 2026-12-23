//! When a device that could not be signed in to is tried again.

use std::time::Duration;

use bh_driver::{Again, DriverError, Fault, Step};
use bh_model::error::ApiError;

pub const SLOW: Duration = Duration::from_secs(5 * 60);
const LOCKED: Duration = Duration::from_secs(30 * 60);

/// Why there is no connection.
pub struct Trouble {
    pub step: Option<Step>,
    pub why: ApiError,
    again: Again,
    lock: Option<Duration>,
}

impl From<DriverError> for Trouble {
    fn from(error: DriverError) -> Self {
        if !error.detail().is_empty() {
            bh_log::debug!("{error}: {}", error.detail());
        }
        let lock = match error.fault() {
            Fault::AuthLocked {
                minutes: Some(minutes),
                ..
            } => Some(Duration::from_secs(u64::from(*minutes).saturating_mul(60))),
            _ => None,
        };
        Self {
            step: Some(error.step()),
            why: error.api_error(),
            again: error.fault().again(),
            lock,
        }
    }
}

impl From<ApiError> for Trouble {
    /// Wrong settings stay wrong until somebody changes them.
    fn from(why: ApiError) -> Self {
        Self {
            step: None,
            why,
            again: Again::No,
            lock: None,
        }
    }
}

/// How long to wait after so many failures before this one. `None`: until something changes.
pub fn pause(trouble: &Trouble, failures: u32) -> Option<Duration> {
    let quick = Duration::from_secs(match failures {
        0 => 1,
        1 => 2,
        2 => 5,
        3 => 10,
        _ => 30,
    });
    match trouble.again {
        Again::No => None,
        Again::Slow => Some(SLOW),
        Again::QuickThenSlow if failures >= 5 => Some(SLOW),
        // Faster tries may lock the account.
        Again::Careful => Some(match failures {
            0 => Duration::from_secs(60),
            1 => Duration::from_secs(10 * 60),
            _ => LOCKED,
        }),
        Again::AfterLock => Some(trouble.lock.unwrap_or(LOCKED)),
        _ => Some(quick),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_password_is_not_tried_often() {
        let trouble = |again, lock| Trouble {
            step: None,
            why: ApiError::new("a.b", "No."),
            again,
            lock,
        };
        let seconds =
            |trouble: &Trouble, failures| pause(trouble, failures).map(|pause| pause.as_secs());
        let careful = trouble(Again::Careful, None);
        assert_eq!(seconds(&careful, 0), Some(60));
        assert_eq!(seconds(&careful, 9), Some(1_800));
        let locked = trouble(Again::AfterLock, Some(Duration::from_secs(300)));
        assert_eq!(seconds(&locked, 0), Some(300));
        let quick = trouble(Again::Quick, None);
        let pauses: Vec<_> = (0..6).filter_map(|n| seconds(&quick, n)).collect();
        assert_eq!(pauses, [1, 2, 5, 10, 30, 30]);
        assert_eq!(seconds(&trouble(Again::No, None), 0), None);
    }
}
