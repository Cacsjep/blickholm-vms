//! Signing in to one device, again and again until it works, and saying what it is. After that
//! the pipeline holds its streams and brings them back when they are lost, and the device is
//! only told what a person wishes of our streams (`wishes`).

use std::net::Ipv4Addr;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use bh_cameras::retry::{SLOW, Trouble, pause};
use bh_cameras::sessions::Sessions;
use bh_cameras::{profiles, seen};
use bh_driver::{At, Call, Connected, Known, Login, Report, Step, StepState, Target};
use bh_model::action::Value;
use bh_model::device::Device;
use bh_model::error::ApiError;
use bh_model::id::DeviceId;
use bh_model::text::{LoginName, Secret, Word};
use bh_session::now;
use tokio::sync::Notify;
use tokio::time::sleep;

use super::setup::{is_through_http, is_through_tls};
use super::{Cameras, Connection, LineState, driver, lock, wishes};
use crate::config::Seen;

/// For signing in, and again for reading what the device is.
pub(super) const LIMIT: Duration = Duration::from_secs(30);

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
