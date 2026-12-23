//! What the tests share: a recording server with one camera, which plays or was recorded.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use bh_archive::{GapReason, PartKind, Storage, StreamKey};
use bh_media::{Codec, Format, Frame, MediaTime, PictureSize, StartPoint, StreamConfig, UtcMicros};
use bh_model::device::Sensor;
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::{SensorId, ServerId, StorageId, StreamId};
use bh_model::stream::Stream;
use bh_model::text::StoragePath;
use bh_node::testing::Folder;
use serde_json::json;
use tokio::time::sleep;

use crate::{
    Belonging, Camera, Cameras, DetectedBy, Line, Motion, MotionViewer, Moved, Needed, OpenStorage,
    Phase, Running, RunningStream, Upcoming, Viewed, Viewer, now,
};

const SERVER: &str = "00000000-0000-4000-8000-000000000001";
const STORAGE: &str = "00000000-0000-4000-8000-000000000002";
const DEVICE: &str = "00000000-0000-4000-8000-000000000003";
pub(crate) const SENSOR: &str = "00000000-0000-4000-8000-000000000004";
pub(crate) const LARGE: &str = "00000000-0000-4000-8000-000000000005";
pub(crate) const SMALL: &str = "00000000-0000-4000-8000-000000000006";
/// The camera has it no more, but it was recorded.
const SOUND: &str = "00000000-0000-4000-8000-000000000008";
const METADATA: &str = "00000000-0000-4000-8000-000000000007";
/// When the recording begins.
pub(crate) const START: i64 = 1_900_000_000_000_000;

pub(crate) fn sensor() -> Sensor {
    let sensor = json!({
        "id": SENSOR, "device": DEVICE, "number": 1, "key": "cam", "name": "Gate",
        "is_on": true, "storage": null,
    });
    serde_json::from_value(sensor).unwrap()
}

/// A large and a small one, and metadata.
pub(crate) fn streams() -> Vec<Stream> {
    let stream = |id: &str, key: &str, width: u32, height: u32| {
        json!({
            "id": id, "sensor": SENSOR, "key": key, "name": key, "profile": "camera",
            "wish": {}, "always_runs": false,
            "offer": {"codec": "h264", "size": {"width": width, "height": height}},
        })
    };
    let all = json!([
        stream(LARGE, "large", 1920, 1080),
        stream(SMALL, "small", 640, 360),
        {
            "id": METADATA, "sensor": SENSOR, "key": "metadata:0", "name": "Metadata",
            "kind": "metadata", "profile": "camera", "always_runs": false,
        }
    ]);
    serde_json::from_value(all).unwrap()
}

/// 25 pictures a second, a start point each second.
pub(crate) fn frame_at(arrival: i64, number: u32) -> Arc<Frame> {
    let format = Format::Picture(PictureSize::new(64, 48).unwrap());
    let sets = vec![vec![0x67, 66, 0, 30, 1], vec![0x68, 1]];
    let config = Arc::new(StreamConfig::new(Codec::H264, format, sets).unwrap());
    let start = if number.is_multiple_of(25) {
        StartPoint::Clean
    } else {
        StartPoint::No
    };
    let time = MediaTime {
        ticks: 90_000 + u64::from(number) * 3_600,
        rate: 90_000.try_into().unwrap(),
    };
    let arrival = UtcMicros::new(arrival).unwrap();
    let data = vec![0, 0, 0, 2, 0x65, 1];
    Arc::new(Frame::new(config, start, time, arrival, 0, data).unwrap())
}

/// A packet of 20 ms of G.711.
fn packet_at(arrival: i64, number: u32) -> Arc<Frame> {
    let format = Format::Sound {
        rate: 8_000,
        channels: 1,
    };
    let config = StreamConfig::new(Codec::G711U, format, Vec::new()).unwrap();
    part(config, arrival, u64::from(number) * 160, vec![0xff; 160])
}

pub(crate) const DOCUMENT: &[u8] = b"<a><b/></a>";

fn document_at(arrival: i64) -> Arc<Frame> {
    let config = StreamConfig::new(Codec::OnvifMetadata, Format::Data, Vec::new()).unwrap();
    part(config, arrival, 0, DOCUMENT.to_vec())
}

fn part(config: StreamConfig, arrival: i64, ticks: u64, data: Vec<u8>) -> Arc<Frame> {
    let time = MediaTime {
        ticks,
        rate: 8_000.try_into().unwrap(),
    };
    let arrival = UtcMicros::new(arrival).unwrap();
    let frame = Frame::new(Arc::new(config), StartPoint::Clean, time, arrival, 0, data);
    Arc::new(frame.unwrap())
}

/// It belongs to the server with this certificate.
pub(crate) struct Owner(pub(crate) Fingerprint);

impl Belonging for Owner {
    fn is_ours(&self, shown: &Fingerprint) -> bool {
        self.0 == *shown
    }
}

pub(crate) struct Fake {
    is_on: bool,
    archive: Arc<Storage>,
    path: StoragePath,
    /// How often its storages were asked for.
    touched: AtomicU64,
    /// The bytes of its streams, more each time.
    bytes: AtomicU64,
    /// Who watches its motion now.
    watchers: Arc<AtomicUsize>,
}

impl Fake {
    /// `is_on`: the camera plays; else 100 frames of it are recorded.
    pub(crate) fn new(is_on: bool, folder: &Folder) -> Self {
        let path = folder.0.join("video");
        let fake = Self {
            is_on,
            archive: Storage::open(&path).unwrap(),
            path: StoragePath::parse(&path.to_string_lossy()).unwrap(),
            touched: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            watchers: Arc::default(),
        };
        if !is_on {
            fake.record();
        }
        fake
    }

    pub(crate) fn touched(&self) -> u64 {
        self.touched.load(Ordering::Relaxed)
    }

    pub(crate) fn watchers(&self) -> usize {
        self.watchers.load(Ordering::Relaxed)
    }

    /// Four groups of 25 frames, 40 ms each, from [`START`] on, with sound all the time and a
    /// document each second.
    fn record(&self) {
        let server = ServerId::parse(SERVER).unwrap();
        let stream = StreamId::parse(LARGE).unwrap();
        let key = StreamKey::of(&server, &sensor().id, &stream);
        let mut writer = self.archive.writer(key);
        for number in 0..100 {
            let frame = frame_at(START + i64::from(number) * 40_000, number);
            writer.write(&frame).unwrap();
        }
        writer.finish(GapReason::Disabled).unwrap();

        let part = |id: &str, kind| {
            let stream = StreamId::parse(id).unwrap();
            let key = StreamKey::of_part(&server, &sensor().id, &stream, kind);
            self.archive.writer(key)
        };
        let mut sound = part(SOUND, PartKind::Sound);
        for number in 0..200 {
            let packet = packet_at(START + i64::from(number) * 20_000, number);
            sound.write(&packet).unwrap();
        }
        sound.finish(GapReason::Disabled).unwrap();
        let mut metadata = part(METADATA, PartKind::Metadata);
        for second in 0..4 {
            let document = document_at(START + second * 1_000_000);
            metadata.write(&document).unwrap();
        }
        metadata.finish(GapReason::Disabled).unwrap();
    }
}

impl Cameras for Fake {
    fn camera(&self, wanted: &SensorId) -> Option<Camera> {
        (wanted.as_str() == SENSOR).then(|| Camera {
            sensor: sensor(),
            streams: streams(),
            line: if self.is_on {
                Line::Connected
            } else {
                Line::Off
            },
        })
    }

    fn running(&self, _: &SensorId) -> Option<Running> {
        let stream = RunningStream {
            stream: StreamId::parse(LARGE).unwrap(),
            phase: Phase::Running,
            step: None,
            error: None,
            again_in: None,
            needed_by: vec![Needed::Viewers { count: 1 }],
            recording: None,
            transport: Some("TCP".to_owned()),
            transport_error: None,
            frames: 1,
            bytes: self.bytes.fetch_add(6, Ordering::Relaxed),
            lost: 0,
            dropped: 0,
            empty: 0,
            ended: 0,
            given_up: None,
        };
        let metadata = RunningStream {
            stream: StreamId::parse(METADATA).unwrap(),
            phase: Phase::Waiting,
            dropped: 3,
            empty: 5,
            given_up: Some(ApiError::new("a.b", "No.")),
            ..stream.clone()
        };
        self.is_on.then(|| Running {
            motion: Motion {
                on: true,
                value: 60,
                threshold: 50,
                detected_by: Some(DetectedBy::FrameSizes),
                detected_why: Some(ApiError::new("a.c", "No.")),
            },
            streams: vec![stream],
            parts: vec![metadata],
        })
    }

    fn view(&self, _: &SensorId, stream: &StreamId) -> Option<Box<dyn Viewer>> {
        let playing = Playing {
            number: 0,
            is_video: stream.as_str() != METADATA,
        };
        self.is_on.then(|| Box::new(playing) as Box<dyn Viewer>)
    }

    fn watch_motion(&self, _: &SensorId) -> Option<Box<dyn MotionViewer>> {
        self.is_on.then(|| {
            self.watchers.fetch_add(1, Ordering::Relaxed);
            Box::new(Moving(self.watchers.clone())) as Box<dyn MotionViewer>
        })
    }

    fn storages(&self) -> Vec<OpenStorage> {
        self.touched.fetch_add(1, Ordering::Relaxed);
        vec![OpenStorage {
            id: StorageId::parse(STORAGE).unwrap(),
            path: self.path.clone(),
            archive: self.archive.clone(),
        }]
    }
}

pub(crate) const CELLS: [u8; 288] = [5; 288];

struct Moving(Arc<AtomicUsize>);

impl MotionViewer for Moving {
    fn next(&mut self) -> Upcoming<'_, Moved> {
        Box::pin(async {
            sleep(Duration::from_millis(20)).await;
            Some(Moved {
                on: true,
                value: 60,
                cells: Some(CELLS.to_vec()),
            })
        })
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Playing {
    /// Of the next frame.
    number: u32,
    /// Or metadata, whose first document is from before.
    is_video: bool,
}

impl Viewer for Playing {
    fn next(&mut self) -> Upcoming<'_> {
        Box::pin(async move {
            sleep(Duration::from_millis(40)).await;
            let is_first = self.number == 0;
            let frame = if self.is_video {
                frame_at(now(), self.number)
            } else {
                document_at(now())
            };
            self.number += 1;
            Some(Viewed {
                frame,
                skipped_before: false,
                is_past: is_first && !self.is_video,
            })
        })
    }

    fn last_known(&self) -> Option<Arc<Frame>> {
        None
    }
}
