//! The task of one stream: keeps its session ready, starts it when somebody needs it, pauses it
//! some seconds after the last need, and makes a new one when it was lost.

use std::sync::Arc;
use std::time::Duration;

use bh_archive::GapReason;
use bh_driver::{At, Call, Device, DriverError, STEP_LIMIT, Session, Step, Transport};
use tokio::time::{Instant, sleep_until};

use crate::again::Tries;
use crate::hub::Hub;
use crate::state::Phase;

/// A stream runs on for so long after the last need, for whoever comes back.
const RUNS_ON: Duration = Duration::from_secs(15);
/// Signing in, reading and setting up take several steps.
const PREPARE_LIMIT: Duration = Duration::from_secs(30);

/// How a stream is reached.
pub(crate) struct Line {
    pub device: Arc<dyn Device>,
    pub at: At,
    /// The driver's key of the stream.
    pub key: String,
    pub transports: Vec<Transport>,
}

/// Goes on until it is aborted. Dropping it ends the session in the device too.
pub(crate) async fn run(hub: Arc<Hub>, mut line: Line) {
    let mut tries = Tries::new(hub.id().as_str());
    loop {
        while is_spare(&hub, tries.is_cold) {
            hub.set_phase(Phase::Idle);
            hub.wake.notified().await;
        }
        let mut started = None;
        let Err(error) = serve(&hub, &line, tries.is_cold, &mut started).await else {
            continue;
        };
        hub.interrupted(GapReason::StreamLost);
        let now = Instant::now();
        let ran = started.map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        let next = tries.next(error.fault(), ran, line.transports.len(), now);
        if next.turn && !line.transports.is_empty() {
            line.transports.rotate_left(1);
        }
        bh_log::warn!("stream {}: {error} {}", hub.id().as_str(), error.detail());
        hub.failed(error.api_error(), next.after);
        wait(&hub, next.after.map(|after| now + after)).await;
    }
}

/// Nobody needs it, and it is not to be kept ready either.
fn is_spare(hub: &Hub, is_cold: bool) -> bool {
    !hub.is_needed() && (is_cold || !hub.is_kept())
}

/// Until the time, or until a person asks.
async fn wait(hub: &Hub, until: Option<Instant>) {
    while !hub.take_try_now() {
        if until.is_some_and(|until| Instant::now() >= until) {
            return;
        }
        woken(hub, until).await;
    }
}

/// Until something changed at the hub, but not longer than the time.
async fn woken(hub: &Hub, until: Option<Instant>) {
    match until {
        Some(until) => tokio::select! {
            () = hub.wake.notified() => {}
            () = sleep_until(until) => {}
        },
        None => hub.wake.notified().await,
    }
}

/// One session. It ends without an error only when it is not kept ready.
async fn serve(
    hub: &Arc<Hub>,
    line: &Line,
    is_cold: bool,
    started: &mut Option<Instant>,
) -> Result<(), DriverError> {
    let call = |limit| Call {
        at: &line.at,
        limit,
        report: &**hub,
    };
    hub.set_phase(Phase::Preparing);
    let mut session = line
        .device
        .prepare(call(PREPARE_LIMIT), &line.key, &line.transports, hub.sink())
        .await?;
    loop {
        hub.set_phase(Phase::Ready);
        hub.set_start(session.start_facts());
        while !hub.is_needed() {
            if let Some(error) = hub.take_ended() {
                return Err(error);
            }
            if is_spare(hub, is_cold) {
                return Ok(());
            }
            hub.wake.notified().await;
        }
        hub.set_phase(Phase::Starting);
        // The start asks for a key frame itself.
        hub.take_key_wanted();
        let running = session.start(call(STEP_LIMIT)).await?;
        let changed = running
            .changed
            .map(|fault| DriverError::new(fault, Step::SetUp, &line.at).api_error());
        hub.set_transport(running.transport, changed);
        *started = Some(Instant::now());
        hub.set_phase(Phase::Running);
        while_needed(hub, session.as_mut(), &call).await?;
        session.pause(call(STEP_LIMIT)).await?;
        hub.interrupted(GapReason::NoMotion);
        *started = None;
    }
}

async fn while_needed<'a>(
    hub: &Hub,
    session: &mut dyn Session,
    call: &impl Fn(Duration) -> Call<'a>,
) -> Result<(), DriverError> {
    let mut pause_at = None;
    loop {
        if let Some(error) = hub.take_ended() {
            return Err(error);
        }
        let now = Instant::now();
        if hub.is_needed() {
            pause_at = None;
        } else if hub.leaves_at_once() || *pause_at.get_or_insert(now + RUNS_ON) <= now {
            return Ok(());
        }
        if hub.take_key_wanted()
            && let Err(error) = session.key_frame(call(STEP_LIMIT)).await
        {
            // The next one comes by itself; only later.
            bh_log::debug!("stream {}: {error}", hub.id().as_str());
        }
        woken(hub, pause_at).await;
    }
}
