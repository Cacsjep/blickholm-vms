//! What a camera does now: for the face of a cell, twice a second at most, and as a whole for
//! `GET /api/media/state`.

use std::sync::Arc;
use std::time::Duration;

use bh_archive::PartKind;
use bh_media::UtcMicros;
use bh_model::error::ApiError;
use bh_model::id::SensorId;
use bh_model::stream::StreamKind;
use serde::Serialize;

use super::beside::{Beside, kind_of};
use super::choice::choose;
use super::message::Wanted;
use super::shelf::{Outcome, Shelf, on_disk};
use super::stamp::{iso, up};
use super::{Camera, Cameras, Line, Motion, Needed, Phase, Running, RunningStream, now};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Told {
    pub(super) track: u16,
    /// The id of the stream that is sent live.
    stream: Option<String>,
    #[serde(flatten)]
    how: How,
    /// Whether any video of the camera is written now.
    recording: bool,
    motion: Motion,
    sound: PartTold,
    metadata: PartTold,
}

/// How the sound or the metadata of a track does.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct PartTold {
    /// The viewer wants it.
    on: bool,
    /// What it does live. `None`: the camera gives none now.
    phase: Option<Phase>,
    /// Why there is none live though there should be.
    error: Option<ApiError>,
    /// Frames that were left out because the line to the viewer was too slow.
    dropped: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct How {
    phase: Phase,
    step: Option<&'static str>,
    error: Option<ApiError>,
    /// Seconds until the next try.
    again_in: Option<u64>,
    needed_by: Vec<Needed>,
}

#[derive(Debug, Serialize)]
pub(super) struct Whole {
    sensor: String,
    motion: Motion,
    streams: Vec<StreamTold>,
    /// The oldest recording.
    recorded_from: Option<String>,
    storages: Vec<StorageTold>,
}

#[derive(Debug, Serialize)]
struct StreamTold {
    stream: String,
    name: String,
    kind: StreamKind,
    #[serde(flatten)]
    how: How,
    recording: bool,
    storage: Option<String>,
    recording_error: Option<ApiError>,
    transport: Option<String>,
    transport_error: Option<ApiError>,
    frames: u64,
    bytes: u64,
    lost: u64,
    /// Sound or metadata that was no use.
    dropped: u64,
    /// Metadata that says nothing. It is not stored.
    empty: u64,
    ended: u32,
    /// Why this sound or metadata has no session now. It comes back by itself.
    given_up: Option<ApiError>,
}

#[derive(Debug, Serialize)]
struct StorageTold {
    storage: String,
    path: String,
    /// Of all recordings in it.
    bytes: u64,
    free: Option<u64>,
    total: Option<u64>,
}

impl Told {
    /// Whether the reader has to hear it at once. The seconds run by themselves.
    pub(super) fn is_news(&self, before: &Self) -> bool {
        let mut same = before.clone();
        same.how.again_in = self.how.again_in;
        same != *self
    }
}

/// `None`: the camera is gone.
pub(super) fn of_track(
    cameras: &Arc<dyn Cameras>,
    (track, sensor): (u16, &SensorId),
    (wanted, width): (Wanted, u32),
    beside: &Beside,
) -> Option<Told> {
    let camera = cameras.camera(sensor)?;
    let state = cameras.running(sensor);
    let chosen = choose(wanted, width, &camera.sensor.uses, &camera.streams);
    let running = state.as_ref().and_then(|state| {
        let chosen = chosen?;
        state.streams.iter().find(|one| one.stream == chosen.id)
    });
    let part = |kind: PartKind| {
        let running = state.as_ref().and_then(|state| {
            let mut of_kind = camera
                .streams
                .iter()
                .filter(|stream| kind_of(stream) == Some(kind));
            of_kind.find_map(|stream| state.parts.iter().find(|one| one.stream == stream.id))
        });
        PartTold {
            on: beside.on(kind).is_some(),
            phase: running.map(|one| one.phase),
            error: running.and_then(|one| one.given_up.clone().or_else(|| one.error.clone())),
            dropped: beside.dropped(kind),
        }
    };
    Some(Told {
        sound: part(PartKind::Sound),
        metadata: part(PartKind::Metadata),
        track,
        stream: chosen.map(|stream| stream.id.as_str().to_owned()),
        how: how(&camera, running),
        recording: state.as_ref().is_some_and(is_recording),
        motion: state.map(|state| state.motion).unwrap_or_default(),
    })
}

fn is_recording(state: &Running) -> bool {
    let mut all = state
        .streams
        .iter()
        .filter_map(|one| one.recording.as_ref());
    all.any(|recording| recording.is_on && recording.error.is_none())
}

/// Until the device is signed in to, its state is that of the stream.
fn how(camera: &Camera, stream: Option<&RunningStream>) -> How {
    let (phase, step, error, again_in) = match (&camera.line, stream) {
        (Line::Connecting { step }, _) => (Phase::Preparing, Some(*step), None, None),
        (
            Line::Failed {
                step,
                why,
                again_at,
            },
            _,
        ) => {
            let left = again_at.map(|at| at.saturating_sub(now()).max(0));
            let seconds = left.and_then(|left| u64::try_from(left / 1_000_000).ok());
            (Phase::Waiting, *step, Some(why.clone()), seconds)
        }
        (Line::Connected, Some(stream)) => (
            stream.phase,
            stream.step,
            stream.error.clone(),
            stream.again_in.as_ref().map(Duration::as_secs),
        ),
        (Line::Connected | Line::Off, _) => (Phase::Idle, None, None, None),
    };
    How {
        phase,
        step,
        error,
        again_in,
        needed_by: stream.map_or_else(Vec::new, |stream| stream.needed_by.clone()),
    }
}

pub(super) async fn whole(cameras: &Arc<dyn Cameras>, sensor: &SensorId) -> Option<Whole> {
    let camera = cameras.camera(sensor)?;
    let state = cameras.running(sensor);
    let streams = camera.streams.iter().map(|stream| {
        let running = state.as_ref().and_then(|state| {
            let mut all = state.streams.iter().chain(&state.parts);
            all.find(|one| one.stream == stream.id)
        });
        let recording = running.and_then(|one| one.recording.as_ref());
        StreamTold {
            stream: stream.id.as_str().to_owned(),
            name: stream.name.as_str().to_owned(),
            kind: stream.kind,
            how: how(&camera, running),
            recording: recording.is_some_and(|one| one.is_on),
            storage: recording.map(|one| one.storage.clone()),
            recording_error: recording.and_then(|one| one.error.clone()),
            transport: running.and_then(|one| one.transport.clone()),
            transport_error: running.and_then(|one| one.transport_error.clone()),
            frames: running.map_or(0, |one| one.frames),
            bytes: running.map_or(0, |one| one.bytes),
            lost: running.map_or(0, |one| one.lost),
            dropped: running.map_or(0, |one| one.dropped),
            empty: running.map_or(0, |one| one.empty),
            ended: running.map_or(0, |one| one.ended),
            given_up: running.and_then(|one| one.given_up.clone()),
        }
    });
    let streams = streams.collect();
    let (for_disk, of) = (cameras.clone(), sensor.clone());
    let read = on_disk(move || {
        let mut shelf = Shelf::open(&*for_disk, &of, None);
        let first = UtcMicros::new(0).ok();
        let first = match first {
            Some(first) => shelf.seek(first)?.hole().and_then(|(_, _, after)| after),
            None => None,
        };
        let storages = for_disk.storages().into_iter().map(|one| {
            let space = one.archive.space().ok();
            StorageTold {
                storage: one.id.as_str().to_owned(),
                path: one.path.as_str().to_owned(),
                bytes: one.archive.bytes(),
                free: space.map(|space| space.free),
                total: space.map(|space| space.total),
            }
        });
        Ok((first, storages.collect()))
    });
    let (first, storages) = read.await.unwrap_or_else(|why| {
        bh_log::warn!("{}", why.error);
        (None, Vec::new())
    });
    Some(Whole {
        sensor: sensor.as_str().to_owned(),
        motion: state.map(|state| state.motion).unwrap_or_default(),
        streams,
        recorded_from: first.and_then(|first| iso(up(first.get()))),
        storages,
    })
}
