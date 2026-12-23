//! Sound and metadata beside the video of a track: which of them the viewer wants, which there
//! are, and how many did not fit through the line.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bh_archive::PartKind;
use bh_media::UtcMicros;
use bh_model::id::SensorId;
use bh_model::stream::{Codec, Stream, StreamKind};
use serde::Serialize;
use tokio::sync::watch;

use super::Cameras;

/// Since when a part is wanted. Switched off and on again it is another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct On {
    number: u32,
    /// What the page shows at that moment, which is behind what was sent already.
    pub(super) from: Option<UtcMicros>,
}

/// Nothing is wanted until the viewer says so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Wish {
    sound: Option<On>,
    metadata: Option<On>,
    number: u32,
}

impl Wish {
    fn of(&self, kind: PartKind) -> Option<On> {
        match kind {
            PartKind::Sound => self.sound,
            PartKind::Metadata => self.metadata,
        }
    }

    /// What is wanted already goes on as it is.
    fn change(&mut self, sound: bool, metadata: bool, from: Option<UtcMicros>) {
        self.number = self.number.wrapping_add(1);
        let number = self.number;
        let next = |now: Option<On>, is_on: bool| {
            let on = now.unwrap_or(On { number, from });
            is_on.then_some(on)
        };
        self.sound = next(self.sound, sound);
        self.metadata = next(self.metadata, metadata);
    }
}

/// Shared by the connection, which hears the viewer, and the task that sends.
#[derive(Default)]
pub(super) struct Beside {
    wish: watch::Sender<Wish>,
    sound: AtomicU64,
    metadata: AtomicU64,
}

impl Beside {
    pub(super) fn want(&self, sound: bool, metadata: bool, from: Option<UtcMicros>) {
        self.wish
            .send_modify(|wish| wish.change(sound, metadata, from));
    }

    pub(super) fn on(&self, kind: PartKind) -> Option<On> {
        self.wish.borrow().of(kind)
    }

    /// Waits until the part is wanted, or until it is not.
    pub(super) async fn until(&self, kind: PartKind, is_on: bool) {
        let mut wish = self.wish.subscribe();
        // The sender is `self`, so this has no error.
        let _ = wish.wait_for(|wish| wish.of(kind).is_some() == is_on).await;
    }

    fn count(&self, kind: PartKind) -> &AtomicU64 {
        match kind {
            PartKind::Sound => &self.sound,
            PartKind::Metadata => &self.metadata,
        }
    }

    /// One was left out because the viewer is too slow.
    pub(super) fn drop_one(&self, kind: PartKind) {
        self.count(kind).fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn dropped(&self, kind: PartKind) -> u64 {
        self.count(kind).load(Ordering::Relaxed)
    }
}

/// A part that can be switched on, as far as it is known before its first frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Part {
    pub(super) kind: &'static str,
    codec: Option<Codec>,
    sample_rate: Option<u32>,
    channels: Option<u8>,
}

impl Part {
    /// `stream`: as the camera has it now, if it still does.
    pub(super) fn new(kind: PartKind, stream: Option<&Stream>) -> Self {
        let offer = stream.map(|stream| &stream.offer);
        Self {
            kind: kind.as_str(),
            codec: offer.and_then(|offer| offer.codec),
            sample_rate: offer.and_then(|offer| offer.sample_rate),
            channels: offer.and_then(|offer| offer.channels),
        }
    }
}

pub(super) fn kind_of(stream: &Stream) -> Option<PartKind> {
    match stream.kind {
        StreamKind::Video => None,
        StreamKind::Sound => Some(PartKind::Sound),
        StreamKind::Metadata => Some(PartKind::Metadata),
    }
}

/// The parts the camera gives live, which are those a rule records. `None` while it is not signed
/// in to.
pub(super) fn live_parts(
    cameras: &Arc<dyn Cameras>,
    sensor: &SensorId,
) -> Option<Vec<(PartKind, Stream)>> {
    let running = cameras.running(sensor)?;
    let streams = cameras.camera(sensor)?.streams;
    let with_kind = |stream: Stream| Some((kind_of(&stream)?, stream));
    let is_given = |stream: &Stream| running.parts.iter().any(|one| one.stream == stream.id);
    Some(
        streams
            .into_iter()
            .filter(is_given)
            .filter_map(with_kind)
            .collect(),
    )
}

/// The parts there are recordings of, at whatever time.
pub(super) fn recorded_parts(cameras: &dyn Cameras, sensor: &SensorId) -> Vec<Part> {
    let mut found = Vec::new();
    for storage in cameras.storages() {
        for key in storage.archive.parts() {
            if key.sensor() == sensor.as_str()
                && let Some(kind) = key.part()
            {
                found.push((kind, key.stream().to_owned()));
            }
        }
    }
    let camera = cameras.camera(sensor);
    let streams = camera.map(|camera| camera.streams).unwrap_or_default();
    let is_of = |stream: &Stream, kind: PartKind| {
        let mut all = found.iter();
        all.any(|(one, id)| *one == kind && id == stream.id.as_str())
    };
    [PartKind::Sound, PartKind::Metadata]
        .into_iter()
        .filter(|kind| found.iter().any(|(one, _)| one == kind))
        .map(|kind| Part::new(kind, streams.iter().find(|stream| is_of(stream, kind))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_on_stays_as_it_is_when_the_other_is_switched() {
        let at = |micros| UtcMicros::new(micros).ok();
        let mut wish = Wish::default();
        assert_eq!((wish.sound, wish.metadata), (None, None));
        wish.change(true, false, at(5));
        let sound = wish.sound;
        assert_eq!(sound.unwrap().from, at(5));
        wish.change(true, true, at(9));
        assert_eq!(wish.sound, sound);
        assert_eq!(wish.metadata.unwrap().from, at(9));
        wish.change(false, true, None);
        assert_eq!(wish.sound, None);
        // The same moment, and yet it begins anew.
        wish.change(true, true, at(5));
        assert_ne!(wish.sound, sound);
    }
}
