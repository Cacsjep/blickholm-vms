//! A camera that plays what a test tells it, on a clock that the test moves.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bh_driver::{
    Answer, At, Call, Description, Device, DriverError, Fault, Health, KeyFrameWay, Running,
    Session, Sink, StartFacts, StartWay, Step, Transport,
};
use bh_media::{Codec, Format, Frame, MediaTime, PictureSize, StartPoint, StreamConfig, UtcMicros};

pub const START: i64 = 1_900_000_000_000_000;
/// 25 pictures a second, a key frame each second.
pub const FRAME: i64 = 40_000;

pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("bh-pipeline-{}-{number}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// When the frame with this number arrives and is shown.
pub fn shown(number: u32) -> UtcMicros {
    UtcMicros::new(START + i64::from(number) * FRAME).unwrap()
}

pub fn number_at(time: UtcMicros) -> u32 {
    u32::try_from((time.get() - START) / FRAME).unwrap()
}

fn config() -> Arc<StreamConfig> {
    let format = Format::Picture(PictureSize::new(64, 48).unwrap());
    let sets = vec![vec![0x67, 66, 0, 30, 1], vec![0x68, 1]];
    Arc::new(StreamConfig::new(Codec::H264, format, sets).unwrap())
}

/// The frame with this number, its one unit of this size.
pub fn frame(number: u32, bytes: u32) -> Arc<Frame> {
    let start = if number.is_multiple_of(25) {
        StartPoint::Clean
    } else {
        StartPoint::No
    };
    let mut payload = bytes.to_be_bytes().to_vec();
    payload.resize(4 + usize::try_from(bytes).unwrap(), 1);
    let media_time = MediaTime {
        ticks: 90_000 + u64::from(number) * 3_600,
        rate: 90_000.try_into().unwrap(),
    };
    let frame = Frame::new(config(), start, media_time, shown(number), 0, payload);
    Arc::new(frame.unwrap())
}

/// What a stream sends: the driver's keys of sound and metadata begin with their kind.
fn config_of(stream: &str) -> Arc<StreamConfig> {
    let (codec, format) = if stream.starts_with("microphone:") {
        let format = Format::Sound {
            rate: 8_000,
            channels: 1,
        };
        (Codec::G711U, format)
    } else if stream.starts_with("metadata:") {
        (Codec::OnvifMetadata, Format::Data)
    } else {
        return config();
    };
    Arc::new(StreamConfig::new(codec, format, vec![]).unwrap())
}

/// A document as a camera sends it when it has nothing to say.
pub fn empty_document(number: u32) -> Arc<Frame> {
    let media_time = MediaTime {
        ticks: 0,
        rate: 90_000.try_into().unwrap(),
    };
    let payload = b"<tt:MetadataStream xmlns:tt=\"a\"></tt:MetadataStream>".to_vec();
    let config = config_of("metadata:0");
    let start = StartPoint::Clean;
    let frame = Frame::new(config, start, media_time, shown(number), 0, payload);
    Arc::new(frame.unwrap())
}

/// The sound of a frame's time, or a document with every key frame.
pub fn beside(stream: &str, number: u32) -> Option<Arc<Frame>> {
    let config = config_of(stream);
    let is_sound = config.codec() == Codec::G711U;
    if !is_sound && !number.is_multiple_of(25) {
        return None;
    }
    let media_time = MediaTime {
        ticks: 8_000 + u64::from(number) * 320,
        rate: 8_000.try_into().unwrap(),
    };
    let (start, payload) = (StartPoint::Clean, vec![b' '; 320]);
    let frame = Frame::new(config, start, media_time, shown(number), 0, payload);
    Some(Arc::new(frame.unwrap()))
}

#[derive(Default)]
struct Line {
    /// Of its session among all that were prepared.
    number: u32,
    sink: Option<Arc<dyn Sink>>,
    is_running: bool,
}

#[derive(Default)]
pub struct FakeCamera {
    lines: Arc<Mutex<BTreeMap<String, Line>>>,
    /// Streams that cannot be made ready, and why.
    pub broken: Mutex<BTreeMap<String, Fault>>,
    /// The most sessions it gives at a time.
    pub limit: Mutex<Option<usize>>,
    pub prepared: AtomicU32,
    /// The streams that were made ready, in that order.
    pub order: Mutex<Vec<String>>,
    pub starts: Arc<AtomicU32>,
    pub keys_asked: Arc<AtomicU32>,
    next: AtomicU32,
}

impl FakeCamera {
    pub fn has_session(&self, stream: &str) -> bool {
        self.lines.lock().unwrap().contains_key(stream)
    }

    pub fn is_running(&self, stream: &str) -> bool {
        let lines = self.lines.lock().unwrap();
        lines.get(stream).is_some_and(|line| line.is_running)
    }

    /// Plays frames in their time to the streams that run; a key frame is large.
    pub async fn play(&self, frames: u32, bytes: u32) {
        for _ in 0..frames {
            let number = self.next.fetch_add(1, Ordering::Relaxed);
            let bytes = if number.is_multiple_of(25) {
                9_000
            } else {
                bytes
            };
            let running: Vec<(String, Arc<dyn Sink>)> = {
                let lines = self.lines.lock().unwrap();
                let running = lines.iter().filter(|(_, line)| line.is_running);
                running
                    .filter_map(|(stream, line)| Some((stream.clone(), line.sink.clone()?)))
                    .collect()
            };
            for (stream, sink) in running {
                let sent = if stream.contains(':') {
                    beside(&stream, number)
                } else {
                    Some(frame(number, bytes))
                };
                if let Some(sent) = sent {
                    let _ = sink.frame(sent);
                }
            }
            tokio::time::sleep(Duration::from_micros(40_000)).await;
        }
    }

    /// Sends this frame in a stream that runs.
    pub fn send(&self, stream: &str, frame: Arc<Frame>) {
        let sink = self.lines.lock().unwrap()[stream].sink.clone().unwrap();
        let _ = sink.frame(frame);
    }

    /// Time in which the camera sends nothing.
    pub async fn silence(&self, frames: u32) {
        self.next.fetch_add(frames, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_micros(40_000) * frames).await;
    }

    /// The connection breaks.
    pub fn lose(&self, stream: &str) {
        let sink = {
            let mut lines = self.lines.lock().unwrap();
            let line = lines.get_mut(stream).unwrap();
            line.is_running = false;
            line.sink.take().unwrap()
        };
        let fault = Fault::NetLost { reason: None };
        sink.ended(DriverError::new(fault, Step::InUse, &at()));
    }
}

pub fn at() -> At {
    At {
        server: "Recorder".into(),
        driver: "fake".into(),
        address: "192.0.2.20".into(),
        device: None,
        log: "the log".into(),
    }
}

impl Device for FakeCamera {
    fn describe<'a>(&'a self, _: Call<'a>) -> Answer<'a, Description> {
        Box::pin(async { Ok(Description::default()) })
    }

    fn health<'a>(&'a self, _: Call<'a>) -> Answer<'a, Health> {
        Box::pin(async { Ok(Health::default()) })
    }

    fn prepare<'a>(
        &'a self,
        _: Call<'a>,
        stream: &'a str,
        _: &'a [Transport],
        sink: Arc<dyn Sink>,
    ) -> Answer<'a, Box<dyn Session>> {
        Box::pin(async move {
            let number = self.prepared.fetch_add(1, Ordering::Relaxed);
            if let Some(fault) = self.broken.lock().unwrap().get(stream) {
                return Err(DriverError::new(fault.clone(), Step::SetUp, &at()));
            }
            let sessions = self.lines.lock().unwrap().len();
            if let Some(limit) = *self.limit.lock().unwrap()
                && sessions >= limit
            {
                let limit = u32::try_from(limit).ok();
                let fault = Fault::DeviceSessionsFull { limit };
                return Err(DriverError::new(fault, Step::SetUp, &at()));
            }
            self.order.lock().unwrap().push(stream.to_owned());
            let line = Line {
                number,
                sink: Some(sink),
                is_running: false,
            };
            self.lines.lock().unwrap().insert(stream.to_owned(), line);
            let session: Box<dyn Session> = Box::new(FakeSession {
                number,
                stream: stream.to_owned(),
                lines: self.lines.clone(),
                starts: self.starts.clone(),
                keys_asked: self.keys_asked.clone(),
            });
            Ok(session)
        })
    }
}

struct FakeSession {
    number: u32,
    stream: String,
    lines: Arc<Mutex<BTreeMap<String, Line>>>,
    starts: Arc<AtomicU32>,
    keys_asked: Arc<AtomicU32>,
}

impl FakeSession {
    fn run(&self, is_running: bool) {
        if let Some(line) = self.lines.lock().unwrap().get_mut(&self.stream) {
            line.is_running = is_running;
        }
    }
}

impl Drop for FakeSession {
    fn drop(&mut self) {
        // A newer session may have taken its place.
        let mut lines = self.lines.lock().unwrap();
        if lines.get(&self.stream).map(|line| line.number) == Some(self.number) {
            lines.remove(&self.stream);
        }
    }
}

impl Session for FakeSession {
    fn start<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, Running> {
        Box::pin(async move {
            self.starts.fetch_add(1, Ordering::Relaxed);
            self.run(true);
            Ok(Running {
                transport: Transport::Tcp,
                changed: None,
                config: config_of(&self.stream),
            })
        })
    }

    fn pause<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, ()> {
        Box::pin(async move {
            self.run(false);
            Ok(())
        })
    }

    fn key_frame<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, KeyFrameWay> {
        Box::pin(async move {
            self.keys_asked.fetch_add(1, Ordering::Relaxed);
            Ok(KeyFrameWay::Rtcp)
        })
    }

    fn start_facts(&self) -> StartFacts {
        StartFacts {
            way: StartWay::Play,
            last: None,
            usual: None,
        }
    }
}
