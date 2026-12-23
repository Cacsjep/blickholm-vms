//! For tests only: a device that plays, for the small configuration of `bh-upward`. The tests of
//! this crate and of the recording server use it; no program does.

// The exception for tests in clippy.toml does not reach a module that is always built.
#![allow(clippy::unwrap_used)]

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bh_driver::{
    About, Allowed, Answer, Call, Changed, Connected, Description, Device, Driver, DriverError,
    Fault, Found, Health, KeyFrameWay, Known, Part, Probe, ProfileMade, ProfilesMade, Running,
    Search, Sensor, Session, Setting, SettingValue, Settings, SignIn, Sink, StartFacts, StartWay,
    Step, StreamFacts, Target, Transport, WantedProfiles, Way,
};
use bh_media::{Codec, Format, Frame, MediaTime, PictureSize, StartPoint, StreamConfig, UtcMicros};
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::StreamId;
use bh_model::name::DisplayName;
use bh_model::stream::{StreamKind, StreamOffer, StreamRole};
use bh_model::text::DriverKey;
use bh_upward::World;
use bh_upward::testing::{LARGE, PASSWORD};
use tokio::task::JoinHandle;

pub const SOUND: &str = "00000000-0000-4000-8000-000000000008";
pub const METADATA: &str = "00000000-0000-4000-8000-000000000009";
/// The device at this address refuses the login.
pub const LOCKED_OUT: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 66);
/// The one at this address takes no stream profiles of ours.
pub const FULL: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 67);
/// The one at this address is signed in to, but gives no stream.
pub const DARK: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 68);

/// The one at this address has a microphone, which it does not let us hear, and metadata.
pub const PARTED: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 69);

/// Adds sound and metadata to the camera of [`bh_upward::testing::puts`]; its rule records the
/// metadata, and the sound if it `is_heard`.
pub fn with_parts(world: &mut World, is_heard: bool) {
    for (id, key, kind) in [
        (SOUND, "microphone:0", StreamKind::Sound),
        (METADATA, "metadata:0", StreamKind::Metadata),
    ] {
        let mut part = world.streams[LARGE].clone();
        part.id = StreamId::parse(id).unwrap();
        part.key = DriverKey::parse(key).unwrap();
        part.name = DisplayName::parse(key).unwrap();
        (part.kind, part.offer) = (kind, StreamOffer::default());
        world.streams.insert(id.to_owned(), part);
    }
    for rule in world.rules.values_mut() {
        (rule.record.sound, rule.record.metadata) = (is_heard, true);
    }
}

/// The changes of each call to the driver.
pub type Told = Arc<Mutex<Vec<Vec<(String, SettingValue)>>>>;

pub fn fake(_: &bh_model::device::Device) -> Result<Box<dyn Driver>, ApiError> {
    Ok(Box::new(Fake::default()))
}

/// 25 pictures a second, a start point each second.
fn frame_at(arrival: i64, number: u32) -> Arc<Frame> {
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

#[derive(Clone, Default)]
pub struct Fake {
    /// How often it was asked for profiles of ours.
    pub asked: Arc<AtomicU32>,
    /// The certificate it shows.
    pub shown: Arc<Mutex<Option<Fingerprint>>>,
    pub told: Told,
    is_full: bool,
    is_dark: bool,
    is_parted: bool,
}

impl Driver for Fake {
    fn about(&self) -> About {
        About {
            id: "fake",
            name: "Fake",
            makers: &[],
            can: &[],
        }
    }

    fn discover<'a>(
        &'a self,
        _: Call<'a>,
        _: Search,
        _: &'a (dyn Fn(Found) + Send + Sync),
    ) -> Answer<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn probe<'a>(&'a self, _: Call<'a>, _: &'a Target) -> Answer<'a, Probe> {
        Box::pin(async { Ok(Probe::No { why: String::new() }) })
    }

    fn connect<'a>(
        &'a self,
        call: Call<'a>,
        target: &'a Target,
        known: &'a Known,
    ) -> Answer<'a, Connected> {
        Box::pin(async move {
            let password = target.login.as_ref().map(|login| login.password.as_str());
            if call.at.address == LOCKED_OUT.to_string() || password != Some(PASSWORD) {
                let fault = Fault::AuthLocked {
                    user: "viewer".to_owned(),
                    minutes: Some(5),
                };
                return Err(DriverError::new(fault, Step::SignIn, call.at));
            }
            let shown = self.shown.lock().unwrap().clone();
            if let Some(expected) = known.certificate.clone()
                && shown.as_ref() != Some(&expected)
            {
                let fault = match shown {
                    Some(shown) => Fault::TlsChanged { expected, shown },
                    None => Fault::TlsLost { reason: None },
                };
                return Err(DriverError::new(fault, Step::Secure, call.at));
            }
            Ok(Connected {
                device: Arc::new(Self {
                    is_full: call.at.address == FULL.to_string(),
                    is_dark: call.at.address == DARK.to_string(),
                    is_parted: call.at.address == PARTED.to_string(),
                    ..self.clone()
                }),
                way: Way {
                    encrypted: false,
                    sign_in: SignIn::Digest,
                },
                certificate: shown,
                warnings: Vec::new(),
            })
        })
    }
}

impl Device for Fake {
    fn describe<'a>(&'a self, _: Call<'a>) -> Answer<'a, Description> {
        let stream = |key: &str| StreamFacts {
            key: key.to_owned(),
            name: key.to_owned(),
            codec: Some(Codec::H264),
            size: None,
            rate: None,
            gop: None,
            role: None,
        };
        let mut streams = vec![stream("large"), stream("small")];
        let h265 = SettingValue::Text("H.265".to_owned());
        let mut told = self.told.lock().unwrap().clone().into_iter().flatten();
        if told.any(|(_, value)| value == h265) {
            streams[0].codec = Some(Codec::H265);
        }
        if self.asked.load(Ordering::Relaxed) > 0 && !self.is_full {
            for (key, role) in [
                ("Blickholm 1 large", StreamRole::Large),
                ("Blickholm 1 small", StreamRole::Small),
            ] {
                streams.push(StreamFacts {
                    role: Some(role),
                    ..stream(key)
                });
            }
        }
        let sensor = Sensor {
            key: "cam".to_owned(),
            name: "cam".to_owned(),
            streams,
            ptz: false,
        };
        let part = |key: &str| Part {
            key: key.to_owned(),
            name: key.to_owned(),
            ..Part::default()
        };
        let parts = |key| self.is_parted.then(|| part(key)).into_iter().collect();
        let (microphones, metadata) = (parts("microphone:0"), parts("metadata:0"));
        Box::pin(async move {
            Ok(Description {
                microphones,
                metadata,
                maker: Some("Maker".to_owned()),
                model: Some("Fake 1".to_owned()),
                sensors: vec![sensor],
                ..Description::default()
            })
        })
    }

    fn settings(&self) -> Option<&dyn Settings> {
        Some(self)
    }

    fn health<'a>(&'a self, _: Call<'a>) -> Answer<'a, Health> {
        Box::pin(async { Ok(Health::default()) })
    }

    fn prepare<'a>(
        &'a self,
        call: Call<'a>,
        stream: &'a str,
        _: &'a [Transport],
        sink: Arc<dyn Sink>,
    ) -> Answer<'a, Box<dyn Session>> {
        if self.is_dark {
            // It is tried again only when a person asks.
            let fault = Fault::SettingRefused {
                setting: "stream".to_owned(),
                value: stream.to_owned(),
                reason: None,
            };
            let why = DriverError::new(fault, Step::SetUp, call.at);
            return Box::pin(async move { Err(why) });
        }
        if stream.starts_with("microphone:") {
            let fault = Fault::DeviceSessionsFull { limit: Some(2) };
            let why = DriverError::new(fault, Step::SetUp, call.at);
            return Box::pin(async move { Err(why) });
        }
        let session: Box<dyn Session> = Box::new(Playing { sink, task: None });
        Box::pin(async move { Ok(session) })
    }
}

impl Settings for Fake {
    fn read<'a>(&'a self, _: Call<'a>, _: Option<&'a str>) -> Answer<'a, Vec<Setting>> {
        let rate = Setting {
            key: "stream.rate".to_owned(),
            value: SettingValue::Decimal(25.0),
            allowed: Allowed::Any,
            unit: None,
            restarts: true,
        };
        Box::pin(async move { Ok(vec![rate]) })
    }

    /// It has no other size, never sends 15 pictures a second, and takes a lower bit rate than
    /// is asked for, and 10 pictures instead of 11.
    fn change<'a>(
        &'a self,
        call: Call<'a>,
        _: Option<&'a str>,
        changes: &'a [(String, SettingValue)],
    ) -> Answer<'a, Vec<Changed>> {
        self.told.lock().unwrap().push(changes.to_vec());
        let is = |value: &SettingValue, rate| *value == SettingValue::Decimal(rate);
        let answer = |(key, value): &(String, SettingValue)| match key.as_str() {
            "stream.rate" if is(value, 11.0) => Changed::DoneOther {
                asked: value.clone(),
                got: SettingValue::Decimal(10.0),
                restarts: true,
            },
            "stream.rate" | "stream.size" if key == "stream.size" || is(value, 15.0) => {
                let fault = Fault::SettingOutOfRange {
                    setting: key.clone(),
                    value: "9x9".to_owned(),
                    allowed: "1920x1080".to_owned(),
                };
                Changed::Failed(DriverError::new(fault, Step::InUse, call.at))
            }
            "stream.bitrate" => Changed::DoneOther {
                asked: value.clone(),
                got: SettingValue::Whole(1_000),
                restarts: false,
            },
            _ => Changed::Done { restarts: true },
        };
        let answers = changes.iter().map(answer).collect();
        Box::pin(async move { Ok(answers) })
    }

    fn create_profiles<'a>(
        &'a self,
        call: Call<'a>,
        _: &'a WantedProfiles,
    ) -> Answer<'a, ProfilesMade> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let made = |stream: &str| {
            if !self.is_full {
                return ProfileMade::Created {
                    stream: format!("Blickholm 1 {stream}"),
                };
            }
            let fault = Fault::StreamProfileNotCreated {
                reason: Some("no room".to_owned()),
                large: "large".to_owned(),
                small: "small".to_owned(),
            };
            ProfileMade::Existing {
                stream: stream.to_owned(),
                why: DriverError::new(fault, Step::SetUp, call.at),
            }
        };
        let made = ProfilesMade {
            large: made("large"),
            small: made("small"),
        };
        Box::pin(async move { Ok(made) })
    }
}

struct Playing {
    sink: Arc<dyn Sink>,
    task: Option<Task>,
}

/// Dropping it ends the task.
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(since.as_micros()).unwrap()
}

impl Session for Playing {
    fn start<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, Running> {
        let sink = self.sink.clone();
        self.task = Some(Task(tokio::spawn(async move {
            for number in 0..=u32::MAX {
                let _ = sink.frame(frame_at(now(), number));
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })));
        Box::pin(async {
            Ok(Running {
                transport: Transport::Tcp,
                changed: None,
                config: frame_at(0, 0).config().clone(),
            })
        })
    }

    fn pause<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, ()> {
        self.task = None;
        Box::pin(async { Ok(()) })
    }

    fn key_frame<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, KeyFrameWay> {
        Box::pin(async { Ok(KeyFrameWay::Rtcp) })
    }

    fn start_facts(&self) -> StartFacts {
        StartFacts {
            way: StartWay::Play,
            last: None,
            usual: None,
        }
    }
}
