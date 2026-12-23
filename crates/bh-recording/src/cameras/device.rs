//! Signing in to one device, again and again until it works, and saying what it is. After that
//! the pipeline holds its streams and brings them back when they are lost, and the device is
//! only told what a person wishes of our streams (`wishes`).

use std::net::Ipv4Addr;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use bh_driver::{
    Again, At, Call, Connected, DriverError, Fault, Known, Login, Report, Step, StepState, Target,
};
use bh_model::action::Value;
use bh_model::device::Device;
use bh_model::error::ApiError;
use bh_model::id::DeviceId;
use bh_model::text::{LoginName, Secret, Word};
use bh_session::now;
use tokio::sync::Notify;
use tokio::time::sleep;

use super::sessions::Sessions;
use super::setup::{is_through_http, is_through_tls};
use super::{Cameras, Connection, LineState, driver, lock, profiles, seen, wishes};
use crate::config::Seen;

/// For signing in, and again for reading what the device is.
pub(super) const LIMIT: Duration = Duration::from_secs(30);
const SLOW: Duration = Duration::from_secs(5 * 60);
const LOCKED: Duration = Duration::from_secs(30 * 60);

/// What a connection is made from. With another one it is made anew.
#[derive(Clone, PartialEq)]
pub(super) struct Access {
    driver: Word,
    address: Ipv4Addr,
    port: Option<NonZeroU16>,
    login: Option<LoginName>,
    password: Option<Secret>,
    path: Option<Value>,
    is_through_http: bool,
    is_through_tls: bool,
    is_on: bool,
}

impl Access {
    pub(super) fn of(device: &Device, password: Option<&Secret>) -> Self {
        Self {
            driver: device.driver.clone(),
            address: device.address,
            port: device.port,
            login: device.login.clone(),
            password: password.cloned(),
            path: driver::path(device),
            is_through_http: is_through_http(device),
            is_through_tls: is_through_tls(device),
            is_on: device.is_on,
        }
    }
}

/// A device that is signed in to.
pub(super) struct Reached {
    pub(super) connected: Connected,
    /// The device of `connected`.
    pub(super) sessions: Arc<Sessions>,
    pub(super) at: At,
    /// As they were reported last.
    pub(super) notices: Vec<ApiError>,
    /// Something changed that the management server has not heard.
    pub(super) is_untold: bool,
}

/// Why there is no connection.
struct Trouble {
    step: Option<Step>,
    why: ApiError,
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

pub(super) async fn keep(cameras: Cameras, id: DeviceId, nudge: Arc<Notify>) {
    let mut failures = 0;
    loop {
        let trouble = match connect(&cameras, &id, &nudge).await {
            Ok(Some(mut reached)) => {
                let connection = Connection {
                    device: reached.sessions.clone(),
                    at: reached.at.clone(),
                };
                cameras.line(id.as_str(), &nudge, LineState::Connected(connection));
                loop {
                    let is_done = wishes::settle(&cameras, &id, &mut reached).await;
                    wait((!is_done).then_some(SLOW), &nudge).await;
                }
            }
            // It was removed, and this task ends with it.
            Ok(None) => return,
            Err(trouble) => trouble,
        };
        let pause = pause(&trouble, failures);
        failures = failures.saturating_add(1);
        let again_at = pause.map(|pause| {
            let micros = i64::try_from(pause.as_micros()).unwrap_or(i64::MAX);
            now().saturating_add(micros)
        });
        bh_log::warn!("{}", trouble.why.error);
        let state = LineState::Failed {
            step: trouble.step,
            why: trouble.why,
            again_at,
        };
        cameras.line(id.as_str(), &nudge, state);
        wait(pause, &nudge).await;
    }
}

/// `None`: until something changes.
async fn wait(pause: Option<Duration>, nudge: &Notify) {
    let waiting = async {
        match pause {
            Some(pause) => sleep(pause).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        () = waiting => {}
        () = nudge.notified() => {}
    }
}

/// How long to wait after so many failures before this one. `None`: until something changes.
fn pause(trouble: &Trouble, failures: u32) -> Option<Duration> {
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

/// `None`: the device is not there any more.
async fn connect(
    cameras: &Cameras,
    id: &DeviceId,
    nudge: &Arc<Notify>,
) -> Result<Option<Reached>, Trouble> {
    let known = {
        let world = lock(&cameras.0.world);
        let password = world.passwords.get(id.as_str()).cloned();
        let device = world.devices.get(id.as_str()).cloned();
        device.map(|device| {
            let is_new = profiles::is_new(&world, &device);
            (device, password, is_new)
        })
    };
    let Some((device, password, is_new)) = known else {
        return Ok(None);
    };
    // The semaphore is never closed.
    let _turn = cameras.0.turns.acquire().await.ok();
    let node = &cameras.0.node;
    let at = At {
        server: node.info().name().as_str().to_owned(),
        driver: device.driver.as_str().to_owned(),
        address: device.address.to_string(),
        device: Some(device.name.as_str().to_owned()),
        log: node.places().log_folder.display().to_string(),
    };
    let steps = Steps { cameras, id, nudge };
    let call = Call {
        at: &at,
        limit: LIMIT,
        report: &steps,
    };
    let target = Target {
        port: device.port.map(NonZeroU16::get),
        login: device.login.as_ref().map(|user| Login {
            user: user.as_str().to_owned(),
            password: password.map_or_else(String::new, |known| known.reveal().to_owned()),
        }),
    };
    let driver = (cameras.0.drivers)(&device)?;
    let known = Known {
        certificate: cameras.expected(&device),
        ..seen::known(&device.seen)
    };
    let mut connected = driver.connect(call, &target, &known).await?;
    if let Some(shown) = &connected.certificate {
        cameras.remember(&device, shown);
    }
    let sessions = Arc::new(Sessions::new(connected.device, nudge.clone()));
    connected.device = sessions.clone();
    let mut description = connected.device.describe(call).await?;
    // A report replaces the notices of the one before, and our profiles are not tried again.
    let mut notices = device.seen.notices.clone();
    if is_new && connected.device.settings().is_some() {
        notices = profiles::make(call, &connected, &description).await;
        description = connected.device.describe(call).await?;
    }
    let found = Seen {
        notices: notices.clone(),
        ..seen::seen(id, &connected, description)
    };
    cameras.outbox().seen(found);
    Ok(Some(Reached {
        connected,
        sessions,
        at,
        notices,
        is_untold: false,
    }))
}

struct Steps<'a> {
    cameras: &'a Cameras,
    id: &'a DeviceId,
    nudge: &'a Arc<Notify>,
}

impl Report for Steps<'_> {
    fn step(&self, step: Step, state: StepState) {
        if state == StepState::Running {
            let state = LineState::Connecting { step };
            self.cameras.line(self.id.as_str(), self.nudge, state);
        }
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
