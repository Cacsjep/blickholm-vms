//! A camera of which only the addresses of its streams are known.

use std::sync::Arc;

use bh_driver::{
    Answer, Call, Description, Device, DriverError, Fault, Health, Part, Sensor, Session, Sink,
    Step, StepState, StreamFacts, Transport,
};
use bh_media::Format;
use bh_rtsp::{Described, Track, TrackKind};

use crate::session::RtspSession;
use crate::{Place, keys, within};

/// It holds no connection: each stream has its own.
pub(crate) struct RtspDevice {
    place: Place,
    paths: Arc<[String]>,
}

impl RtspDevice {
    pub fn new(place: Place, paths: Arc<[String]>) -> Self {
        Self { place, paths }
    }

    async fn find(
        &self,
        call: Call<'_>,
        key: &str,
        ways: &[bh_rtsp::Transport],
    ) -> Result<(Described, Track), DriverError> {
        let path = keys::path(key);
        let missing = |offered: Vec<String>| {
            let fault = Fault::StreamProfileMissing {
                profile: keys::name(key),
                offered,
            };
            DriverError::new(fault, Step::SetUp, call.at)
        };
        if !self.paths.iter().any(|known| known == path) {
            return Err(missing(self.paths.iter().map(|p| keys::name(p)).collect()));
        }
        let described = self.place.describe(call, path, ways).await?;
        let place = keys::of(path, described.tracks()).position(|known| known == key);
        match place
            .and_then(|place| described.tracks().get(place))
            .cloned()
        {
            Some(track) => Ok((described, track)),
            None => {
                let tracks = described.tracks().iter();
                Err(missing(
                    tracks.map(|track| track.encoding.clone()).collect(),
                ))
            }
        }
    }
}

impl Device for RtspDevice {
    /// All streams belong to one sensor: RTSP does not tell sensors apart. `missing` stays empty,
    /// because what RTSP does not say is unknown and not missing.
    fn describe<'a>(&'a self, call: Call<'a>) -> Answer<'a, Description> {
        Box::pin(async move {
            call.report.step(Step::ReadStreams, StepState::Running);
            let mut description = Description::default();
            let mut streams = Vec::new();
            for path in self.paths.iter() {
                let described = self.place.look(call, path).await?;
                let tracks = described.tracks();
                for (track, key) in tracks.iter().zip(keys::of(path, tracks)) {
                    match track.kind {
                        TrackKind::Video => streams.push(facts(track, key, keys::name(path))),
                        TrackKind::Sound => description.microphones.push(part(track, key, path)),
                        TrackKind::Metadata => description.metadata.push(part(track, key, path)),
                        TrackKind::Other => {}
                    }
                }
            }
            let found = vec![("streams", list(&streams))];
            description.sensors = vec![Sensor {
                key: "1".to_owned(),
                name: "1".to_owned(),
                streams,
                ptz: false,
            }];
            call.report.step(Step::ReadStreams, StepState::Done(found));
            Ok(description)
        })
    }

    /// Nothing of it is told over RTSP, but the camera is asked, so one that is away is an error.
    fn health<'a>(&'a self, call: Call<'a>) -> Answer<'a, Health> {
        Box::pin(async move {
            if let Some(path) = self.paths.first() {
                self.place.look(call, path).await?;
            }
            Ok(Health::default())
        })
    }

    /// The first of `transports` that goes the way of the device; of an encrypted one, the first
    /// that it has. UDP changes to TCP by itself when no packet arrives; `Running` then says why.
    /// Sound and metadata are prepared by their keys, too.
    fn prepare<'a>(
        &'a self,
        call: Call<'a>,
        stream: &'a str,
        transports: &'a [Transport],
        sink: Arc<dyn Sink>,
    ) -> Answer<'a, Box<dyn Session>> {
        Box::pin(async move {
            call.report.step(Step::SetUp, StepState::Running);
            let ways = self.place.ours(transports);
            if ways.is_empty() {
                let fault = Fault::StreamTransportRefused {
                    asked: transports.first().copied().unwrap_or(Transport::Udp),
                    offered: self.place.offered(),
                };
                return Err(DriverError::new(fault, Step::SetUp, call.at));
            }
            let (described, track) = self.find(call, stream, &ways).await?;
            let setting_up = described.prepare(&track, sink);
            let session = within(call, "SETUP", Step::SetUp, setting_up).await?;
            let in_use = session.transport();
            let done = vec![
                ("stream", keys::name(stream)),
                ("transport", in_use.transport.named().to_string()),
            ];
            call.report.step(Step::SetUp, StepState::Done(done));
            if let Some(why) = in_use.changed {
                let why = DriverError::new(why, Step::SetUp, call.at);
                call.report.step(Step::SetUp, StepState::Notice(why));
            }
            Ok(Box::new(RtspSession::new(session)) as Box<dyn Session>)
        })
    }
}

/// Sound or metadata, as the description of the stream says it is sent.
fn part(track: &Track, key: String, path: &str) -> Part {
    let (sample_rate, channels) = match track.config.as_ref().map(|config| config.format()) {
        Some(Format::Sound { rate, channels }) => (Some(rate), Some(channels)),
        _ => (None, None),
    };
    Part {
        key,
        name: format!("{} {}", keys::name(path), track.encoding),
        codec: track.codec,
        sample_rate,
        channels,
        ..Part::default()
    }
}

fn facts(track: &Track, key: String, name: String) -> StreamFacts {
    let size = track
        .config
        .as_ref()
        .and_then(|config| match config.format() {
            Format::Picture(size) => Some(size),
            _ => None,
        });
    StreamFacts {
        key,
        name,
        codec: track.codec,
        size,
        rate: None,
        gop: None,
        role: None,
    }
}

/// `/live 1920 x 1080 H.264, /small`
fn list(streams: &[StreamFacts]) -> String {
    let one = |stream: &StreamFacts| {
        let size = stream.size.map(|size| format!(" {size}"));
        let codec = stream.codec.map(|codec| format!(" {codec}"));
        format!(
            "{}{}{}",
            stream.name,
            size.unwrap_or_default(),
            codec.unwrap_or_default()
        )
    };
    streams.iter().map(one).collect::<Vec<_>>().join(", ")
}
