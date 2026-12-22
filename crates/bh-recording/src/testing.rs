//! What the tests of several features share: a small configuration, and a device that plays.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bh_driver::{
    About, Allowed, Answer, Call, Changed, Connected, Description, Device, Driver, DriverError,
    Fault, Found, Health, KeyFrameWay, Known, Probe, ProfileMade, ProfilesMade, Running, Search,
    Sensor, Session, Setting, SettingValue, Settings, SignIn, Sink, StartFacts, StartWay, Step,
    StreamFacts, Target, Transport, WantedProfiles, Way,
};
use bh_media::{Codec, Format, Frame, MediaTime, PictureSize, StartPoint, StreamConfig, UtcMicros};
use bh_model::change::{ConfigChange, Put, Revision};
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::DeviceId;
use bh_model::service::ServiceKind;
use bh_model::text::Secret;
use bh_node::Node;
use bh_node::testing::{Folder, node};
use bh_session::{Task, now};
use serde_json::json;

use crate::cameras::Cameras;
use crate::config::{DevicePassword, Handed};

pub(crate) const SERVER: &str = "00000000-0000-4000-8000-000000000001";
pub(crate) const STORAGE: &str = "00000000-0000-4000-8000-000000000002";
pub(crate) const DEVICE: &str = "00000000-0000-4000-8000-000000000003";
pub(crate) const SENSOR: &str = "00000000-0000-4000-8000-000000000004";
pub(crate) const LARGE: &str = "00000000-0000-4000-8000-000000000005";
pub(crate) const SMALL: &str = "00000000-0000-4000-8000-000000000006";
const RULE: &str = "00000000-0000-4000-8000-000000000007";
pub(crate) const PASSWORD: &str = "only for the tests";
/// The device at this address refuses the login.
pub(crate) const LOCKED_OUT: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 66);
/// The one at this address takes no stream profiles of ours.
pub(crate) const FULL: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 67);
/// The one at this address is signed in to, but gives no stream.
pub(crate) const DARK: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 68);

/// A camera with a large and a small stream, a storage and the rule that comes with the system.
pub(crate) fn puts() -> Vec<Put> {
    puts_at("recordings")
}

pub(crate) fn puts_at(path: &str) -> Vec<Put> {
    let stream = |id: &str, key: &str, width: u32, height: u32| {
        json!({"kind": "stream", "value": {
            "id": id, "sensor": SENSOR, "key": key, "name": key, "profile": "camera",
            "wish": {}, "always_runs": false,
            "offer": {"codec": "h264", "size": {"width": width, "height": height}},
        }})
    };
    let all = json!([
        {"kind": "storage", "value": {
            "id": STORAGE, "server": SERVER, "name": "Recordings", "path": path,
            "keep": {"days": 30, "limit_gb": null}, "reserve_gb": 1, "is_default": true,
        }},
        {"kind": "device", "value": {
            "id": DEVICE, "server": SERVER, "name": "Gate", "driver": "rtsp",
            "address": "192.0.2.20", "port": null, "login": "viewer", "is_on": true,
        }},
        {"kind": "sensor", "value": {
            "id": SENSOR, "device": DEVICE, "number": 1, "key": "cam", "name": "Gate",
            "is_on": true, "storage": null,
        }},
        stream(LARGE, "large", 1920, 1080),
        stream(SMALL, "small", 640, 360),
    ]);
    let mut all: Vec<Put> = serde_json::from_value(all).unwrap();
    let rule = bh_model::rule::Rule::shipped(bh_model::id::RuleId::parse(RULE).unwrap());
    all.push(Put::Rule(rule));
    all
}

pub(crate) fn handed(revision: u64, full: bool, put: Vec<Put>) -> Handed {
    let is_device = |put: &Put| matches!(put, Put::Device(one) if one.id.as_str() == DEVICE);
    let password = DevicePassword {
        device: DeviceId::parse(DEVICE).unwrap(),
        password: Secret::new(PASSWORD.to_owned()),
    };
    let passwords = put.iter().any(is_device).then_some(password);
    Handed {
        change: ConfigChange {
            revision: Revision(revision),
            full,
            put,
            gone: Vec::new(),
        },
        passwords: passwords.into_iter().collect(),
    }
}

/// The changes of each call to the driver.
type Told = Arc<Mutex<Vec<Vec<(String, SettingValue)>>>>;

/// Cameras whose devices are played by [`Fake`].
pub(crate) struct Rig {
    pub(crate) cameras: Cameras,
    pub(crate) node: Node,
    pub(crate) folder: Folder,
    /// How often a device was asked for profiles of ours.
    pub(crate) asked: Arc<AtomicU32>,
    /// The certificate the devices show.
    pub(crate) shown: Arc<Mutex<Option<Fingerprint>>>,
    pub(crate) told: Told,
}

impl Rig {
    pub(crate) fn new() -> Self {
        let (node, folder) = node(ServiceKind::Recording);
        let played = Fake::default();
        let (asked, shown) = (played.asked.clone(), played.shown.clone());
        let told = played.told.clone();
        let driver = move |_: &bh_model::device::Device| -> Result<Box<dyn Driver>, ApiError> {
            Ok(Box::new(played.clone()))
        };
        Self {
            cameras: Cameras::new(&node, Arc::new(driver)),
            node,
            folder,
            asked,
            shown,
            told,
        }
    }

    /// The camera of [`puts`], with a storage in the folder of this test.
    pub(crate) fn puts(&self) -> Vec<Put> {
        puts_at(&self.folder.0.join("video").to_string_lossy())
    }
}

pub(crate) fn fake(_: &bh_model::device::Device) -> Result<Box<dyn Driver>, ApiError> {
    Ok(Box::new(Fake::default()))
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

#[derive(Clone, Default)]
pub(crate) struct Fake {
    asked: Arc<AtomicU32>,
    shown: Arc<Mutex<Option<Fingerprint>>>,
    pub(crate) told: Told,
    is_full: bool,
    is_dark: bool,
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
        };
        let mut streams = vec![stream("large"), stream("small")];
        let h265 = SettingValue::Text("H.265".to_owned());
        let mut told = self.told.lock().unwrap().clone().into_iter().flatten();
        if told.any(|(_, value)| value == h265) {
            streams[0].codec = Some(Codec::H265);
        }
        if self.asked.load(Ordering::Relaxed) > 0 && !self.is_full {
            streams.push(stream("Blickholm 1 large"));
            streams.push(stream("Blickholm 1 small"));
        }
        let sensor = Sensor {
            key: "cam".to_owned(),
            name: "cam".to_owned(),
            streams,
            ptz: false,
        };
        Box::pin(async move {
            Ok(Description {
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

impl Session for Playing {
    fn start<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, Running> {
        let sink = self.sink.clone();
        self.task = Some(Task::spawn(async move {
            for number in 0..=u32::MAX {
                let _ = sink.frame(frame_at(now(), number));
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        }));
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
