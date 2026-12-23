//! What a person wishes of our own streams, brought to a device that is connected: once for each
//! change. Afterwards the device is asked what it sends now, and the management server is told.

use bh_cameras::seen;
use bh_cameras::wishes::{Quiet, bring, of_stream, ours, still_true};
use bh_driver::{Call, DriverError, Fault, Step};
use bh_model::id::DeviceId;
use bh_model::stream::{Stream, StreamWish};

use super::device::{LIMIT, Reached};
use super::{Cameras, lock, parts};
use crate::config::Seen;

/// Brings what the device has not been told yet. `false`: it could not be asked, so this has to
/// be tried again.
pub(super) async fn settle(cameras: &Cameras, id: &DeviceId, reached: &mut Reached) -> bool {
    let (open, mut notices, of_parts) = {
        let world = lock(&cameras.0.world);
        let lines = lock(&cameras.0.lines);
        let known = |stream: &str| lines.wishes.get(stream).copied().unwrap_or_default();
        let (open, settled): (Vec<Stream>, Vec<Stream>) =
            ours(&world, id).partition(|one| known(one.id.as_str()) != one.wish);
        let of_parts = parts::notices(&world, id, &reached.sessions);
        (open, still_true(&reached.notices, &settled), of_parts)
    };
    let mut is_done = true;
    let at = reached.at.clone();
    let call = Call {
        at: &at,
        limit: LIMIT,
        report: &Quiet,
    };
    // The semaphore is never closed.
    let _turn = match (open.is_empty(), reached.is_untold) {
        (true, false) => None,
        _ => cameras.0.turns.acquire().await.ok(),
    };
    for stream in &open {
        let mut said = Vec::new();
        let mut is_told = true;
        if stream.wish != StreamWish::default()
            && let Some(settings) = reached.connected.device.settings()
        {
            let outcome = bring(call, settings, stream).await;
            reached.is_untold |= outcome.is_changed;
            if outcome.restarts {
                let fault = Fault::StreamEnded {
                    stream: stream.name.as_str().to_owned(),
                    reason: Some("its settings were changed".to_owned()),
                };
                let why = DriverError::new(fault, Step::InUse, &at);
                reached.sessions.end(stream.key.as_str(), why);
            }
            (said, is_told) = (outcome.notices, outcome.is_told);
        }
        for why in said {
            let why = of_stream(why, stream);
            bh_log::warn!("{}", why.error);
            notices.push(why);
        }
        is_done &= is_told;
        if is_told {
            let mut lines = lock(&cameras.0.lines);
            lines
                .wishes
                .insert(stream.id.as_str().to_owned(), stream.wish);
        }
    }
    notices.extend(of_parts);
    reached.is_untold |= notices != reached.notices;
    reached.notices = notices;
    if !reached.is_untold {
        return is_done;
    }
    match reached.connected.device.describe(call).await {
        Ok(description) => {
            let found = Seen {
                notices: reached.notices.clone(),
                ..seen::seen(id, &reached.connected, description)
            };
            cameras.outbox().seen(found);
            reached.is_untold = false;
            is_done
        }
        Err(why) => {
            bh_log::warn!("{why}");
            false
        }
    }
}
