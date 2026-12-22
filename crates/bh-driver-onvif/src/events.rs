//! One subscription for a device: listened to, prolonged, and asked for anew when it is lost.

use std::time::{Duration, Instant};

use bh_driver::{
    Answer, Call, DeviceEvent, DriverError, EventKind, EventSink, EventState, Events, Step,
    StepState,
};
use bh_onvif::{CameraEvent, EventSource, Failure, Subscription};
use tokio::time::sleep;

use crate::device::{Layout, OnvifDevice};
use crate::errors::{error, is_sign_in, within};
use crate::keys;
use crate::lasting::Lasting;

/// A subscription that is lost sooner than this counts as one that does not work.
const SHORT: Duration = Duration::from_secs(10);
/// After so many of those in a row the watch ends with the reason.
const MAX_SHORT: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);
/// Of what a camera offers so many letters go into the log and the report.
const MAX_LIST: usize = 1000;

impl OnvifDevice {
    async fn listen(
        &self,
        call: Call<'_>,
        kinds: &[EventKind],
        sink: &dyn EventSink,
    ) -> Result<(), DriverError> {
        let mut lasting = Lasting::default();
        let mut short = 0;
        let mut subscription = self.subscribe(call, kinds).await?;
        tell(call, &subscription);
        loop {
            let began = Instant::now();
            let failure = self
                .follow(&mut subscription, kinds, &mut lasting, sink)
                .await;
            short = if began.elapsed() < SHORT {
                short + 1
            } else {
                0
            };
            if is_sign_in(&failure.fault) || short >= MAX_SHORT {
                return Err(error(failure, Step::InUse, call.at));
            }
            bh_log::info!(
                "{}: its events were lost and are asked for again: {failure}",
                call.at.address
            );
            if short > 0 {
                sleep(PAUSE).await;
            }
            subscription = self.subscribe(call, kinds).await?;
            lasting.begin_again();
        }
    }

    async fn subscribe(
        &self,
        call: Call<'_>,
        kinds: &[EventKind],
    ) -> Result<Subscription, DriverError> {
        let asking = async {
            let subscription = self.camera.subscribe(kinds).await;
            subscription.map_err(|failure| error(failure, Step::InUse, call.at))
        };
        within(call, "CreatePullPointSubscription", Step::InUse, asking).await
    }

    /// Until the subscription is lost.
    async fn follow(
        &self,
        subscription: &mut Subscription,
        kinds: &[EventKind],
        lasting: &mut Lasting,
        sink: &dyn EventSink,
    ) -> Failure {
        loop {
            let events = match subscription.next().await {
                Ok(events) => events,
                Err(failure) => return failure,
            };
            // How things stand comes first, so anything else says that this is through.
            let is_settled = events.is_empty() || events.iter().any(|event| !event.present);
            let layout = self.layout();
            for event in events {
                if kinds.is_empty() || kinds.contains(&event.kind) {
                    hand_on(&layout, event, lasting, sink);
                }
            }
            if is_settled {
                lasting
                    .settle()
                    .into_iter()
                    .for_each(|event| sink.event(event));
            }
        }
    }
}

fn hand_on(layout: &Layout, event: CameraEvent, lasting: &mut Lasting, sink: &dyn EventSink) {
    let part = part_of(layout, &event.kind, event.source.as_ref());
    let of = |state| DeviceEvent {
        part: part.clone(),
        kind: event.kind.clone(),
        state,
        present: event.present,
    };
    let Some(state) = event.state else {
        // A moment: the contract knows only what lasts, so it starts and ends at once.
        if !event.present {
            sink.event(of(EventState::Start));
            sink.event(of(EventState::End));
        }
        return;
    };
    let source = event.source.as_ref().map(|source| source.token.as_str());
    let cause = format!(
        "{}\n{}\n{}",
        event.topic,
        source.unwrap_or_default(),
        event.rule.as_deref().unwrap_or_default()
    );
    if let Some(event) = lasting.take(of(state), cause) {
        sink.event(event);
    }
}

/// The key of the part an event is about. A camera names a sensor by itself or by its
/// configuration, and one with a single sensor often not at all.
fn part_of(layout: &Layout, kind: &EventKind, source: Option<&EventSource>) -> String {
    let sensors = layout.sensors();
    let only = || match (sensors.as_slice(), kind) {
        ([one], EventKind::Motion | EventKind::Tampering) => keys::key(keys::SENSOR, one),
        _ => keys::DEVICE.to_owned(),
    };
    let Some(EventSource { item, token }) = source else {
        return only();
    };
    match (kind, item.as_str()) {
        (EventKind::Input, _) | (_, "InputToken") => return keys::key(keys::INPUT, token),
        (_, "RelayToken") => return keys::key(keys::OUTPUT, token),
        _ => {}
    }
    let names_video = !matches!(kind, EventKind::Other(_)) || item.starts_with("VideoSource");
    if !names_video {
        return keys::DEVICE.to_owned();
    }
    if sensors.contains(&token.as_str()) {
        return keys::key(keys::SENSOR, token);
    }
    let mut sources = layout.profiles.iter().filter_map(|one| one.source.as_ref());
    sources
        .find(|source| source.configuration == *token)
        .map_or_else(only, |source| keys::key(keys::SENSOR, &source.sensor))
}

/// What the camera has not, and what it offers instead, so that a person who waits for motion
/// finds the reason.
fn tell(call: Call<'_>, subscription: &Subscription) {
    let offered: String = subscription.offered().join(", ");
    let offered: String = offered.chars().take(MAX_LIST).collect();
    let mut found = vec![("offered", offered.clone())];
    if !subscription.missing().is_empty() {
        let missing = subscription.missing().iter();
        let missing: Vec<String> = missing.map(|kind| format!("{kind:?}")).collect();
        let missing = missing.join(", ").to_lowercase();
        bh_log::info!(
            "{}: it reports no {missing}. It offers: {offered}",
            call.at.address
        );
        found.push(("missing", missing));
    }
    call.report.step(Step::InUse, StepState::Done(found));
}

impl Events for OnvifDevice {
    /// Each call is one subscription in the camera, which has few: ask once for each device.
    fn watch<'a>(
        &'a self,
        call: Call<'a>,
        kinds: &'a [EventKind],
        sink: &'a dyn EventSink,
    ) -> Answer<'a, ()> {
        Box::pin(self.listen(call, kinds, sink))
    }
}

#[cfg(test)]
mod tests {
    use bh_onvif::{Profile, VideoSource};

    use super::*;

    fn layout(sensors: &[&str]) -> Layout {
        let profile = |sensor: &&str| Profile {
            token: format!("p{sensor}"),
            name: String::new(),
            source: Some(VideoSource {
                configuration: format!("c{sensor}"),
                sensor: (*sensor).to_owned(),
            }),
            encoder: None,
        };
        Layout {
            profiles: sensors.iter().map(profile).collect(),
            ..Layout::default()
        }
    }

    fn part(layout: &Layout, kind: EventKind, source: Option<(&str, &str)>) -> String {
        let source = source.map(|(item, token)| EventSource {
            item: item.to_owned(),
            token: token.to_owned(),
        });
        part_of(layout, &kind, source.as_ref())
    }

    #[test]
    fn an_event_finds_its_part() {
        let (one, two) = (layout(&["0"]), layout(&["0", "1"]));
        let motion = || EventKind::Motion;
        let other = || EventKind::Other("tns1:Device/x".to_owned());
        for (found, wanted) in [
            (part(&two, motion(), Some(("Source", "1"))), "sensor:1"),
            (
                part(
                    &two,
                    motion(),
                    Some(("VideoSourceConfigurationToken", "c1")),
                ),
                "sensor:1",
            ),
            (part(&two, motion(), Some(("Source", "9"))), "device"),
            (part(&one, motion(), Some(("Source", "9"))), "sensor:0"),
            (part(&one, motion(), None), "sensor:0"),
            (part(&two, motion(), None), "device"),
            (
                part(&one, EventKind::Input, Some(("InputToken", "0"))),
                "input:0",
            ),
            (part(&one, other(), Some(("RelayToken", "2"))), "output:2"),
            (part(&one, other(), Some(("PSU", "0"))), "device"),
            (part(&one, other(), None), "device"),
        ] {
            assert_eq!(found, wanted);
        }
    }
}
