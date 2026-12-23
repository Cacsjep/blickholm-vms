//! The whole driver against the camera of `bh-rtsp`'s tests.

use std::sync::Mutex;

use bh_driver::{At, Report, Running, Sink, StartWay, Take, Transport};
use bh_media::{Codec, Frame, FrameKind};
use bh_rtsp::testing::camera::{Camera, Script, Udp, login};

use super::*;

mod secure;

const LONG: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Steps(Mutex<Vec<(Step, bool)>>);

impl Report for Steps {
    fn step(&self, step: Step, state: StepState) {
        let done = state != StepState::Running;
        self.0.lock().unwrap().push((step, done));
    }
}

#[derive(Default)]
struct Collector(Mutex<Vec<Arc<Frame>>>);

impl Sink for Collector {
    fn frame(&self, frame: Arc<Frame>) -> Take {
        self.0.lock().unwrap().push(frame);
        Take::Taken
    }

    fn ended(&self, reason: DriverError) {
        panic!("{reason}");
    }
}

fn at() -> At {
    At {
        server: "rec-1".to_owned(),
        driver: "rtsp".to_owned(),
        address: "127.0.0.1".to_owned(),
        device: None,
        log: "the log".to_owned(),
    }
}

fn target(camera: &Camera) -> Target {
    Target {
        port: Some(camera.port),
        login: Some(login()),
    }
}

fn driver(paths: &[&str]) -> RtspDriver {
    let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
    RtspDriver::new(&paths).unwrap()
}

fn code<T>(result: Result<T, DriverError>) -> &'static str {
    result.map_or_else(|error| error.fault().code(), |_| "ok")
}

const DIGEST: Script = Script {
    challenge: Some("Digest realm=\"camera\", nonce=\"abc\""),
    paths: &["/large", "/small?b=1"],
    ..Script::USUAL
};

#[test]
fn paths_are_checked_when_they_are_typed() {
    let paths = |driver: RtspDriver| driver.paths.to_vec();
    assert_eq!(paths(driver(&[])), ["/"]);
    assert_eq!(paths(driver(&[" a?b=1", "/a?b=1", "/c"])), ["/a?b=1", "/c"]);
    for bad in ["/a b", "/a#1", &"a".repeat(MAX_PATH)] {
        assert!(RtspDriver::new(&[bad.to_owned()]).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn a_camera_from_connecting_to_its_frames() {
    let camera = Camera::new(DIGEST).await;
    let (at, steps) = (at(), Steps::default());
    let call = Call {
        at: &at,
        limit: LONG,
        report: &steps,
    };
    let driver = driver(&["/large", "/small?b=1"]);
    let known = Known::default();
    let connected = driver.connect(call, &target(&camera), &known).await;
    let connected = connected.unwrap();
    assert_eq!(connected.way.sign_in, SignIn::Digest);
    let codes: Vec<&str> = connected.warnings.iter().map(Warning::code).collect();
    assert_eq!(codes, ["driver.open.video"]);

    let device = connected.device;
    let description = device.describe(call).await.unwrap();
    assert_eq!(description.model, None);
    let streams = &description.sensors[0].streams;
    let keys: Vec<&str> = streams.iter().map(|stream| stream.key.as_str()).collect();
    assert_eq!(keys, ["/large", "/small?b=1"]);
    assert_eq!(streams[1].name, "/small");
    assert_eq!(streams[0].codec, Some(Codec::H264));
    assert_eq!(streams[0].size.unwrap().to_string(), "640 x 360");
    device.health(call).await.unwrap();

    let sink = Arc::new(Collector::default());
    let to = Arc::clone(&sink);
    let transports = [Transport::Tcp];
    let ready = device.prepare(call, "/small?b=1", &transports, to).await;
    let mut session = ready.unwrap();
    assert_eq!(session.start_facts().last, None);
    let running = session.start(call).await.unwrap();
    assert_eq!(running.transport, Transport::Tcp);
    assert!(sink.0.lock().unwrap()[0].is_key_frame());
    let facts = session.start_facts();
    assert_eq!(facts.way, StartWay::Play);
    assert!(facts.last.is_some());
    assert_eq!(session.key_frame(call).await.unwrap().to_string(), "RTCP");
    session.pause(call).await.unwrap();

    let steps = steps.0.lock().unwrap();
    let done = steps.iter().filter(|(_, done)| *done);
    let done: Vec<Step> = done.map(|(step, _)| *step).collect();
    assert_eq!(
        done,
        [
            Step::Find,
            Step::SignIn,
            Step::ReadStreams,
            Step::SetUp,
            Step::FirstFrame
        ]
    );
}

#[tokio::test]
async fn failures_have_their_codes() {
    let camera = Camera::new(DIGEST).await;
    let (at, steps) = (at(), Steps::default());
    let call = Call {
        at: &at,
        limit: LONG,
        report: &steps,
    };
    let right = target(&camera);
    let known = Known::default();
    let elsewhere = driver(&["/other"]);
    let missing = elsewhere.connect(call, &right, &known).await;
    assert_eq!(code(missing), "driver.stream.address_wrong");

    let driver = driver(&["/large"]);
    let nobody = Target {
        login: None,
        ..right.clone()
    };
    let refused = driver.connect(call, &nobody, &known).await;
    assert_eq!(code(refused), "driver.auth.missing");

    let device = driver.connect(call, &right, &known).await.unwrap().device;
    let cases: [(&str, &[Transport], &str); 3] = [
        (
            "/small?b=1",
            &[Transport::Tcp],
            "driver.stream.profile_missing",
        ),
        (
            "/large#2",
            &[Transport::Tcp],
            "driver.stream.profile_missing",
        ),
        (
            "/large",
            &[Transport::Tls],
            "driver.stream.transport_refused",
        ),
    ];
    for (stream, transports, expected) in cases {
        let sink = Arc::new(Collector::default());
        let refused = device.prepare(call, stream, transports, sink).await;
        assert_eq!(code(refused), expected, "{stream}");
    }
    let own = [127, 0, 0, 1].into();
    let found = driver
        .discover(call, Search::Network { own }, &|_| {})
        .await;
    assert_eq!(code(found), "driver.discover.blocked");
}

#[tokio::test]
async fn a_weaker_sign_in_than_before_is_not_taken() {
    let (at, steps) = (at(), Steps::default());
    let call = Call {
        at: &at,
        limit: LONG,
        report: &steps,
    };
    let known = Known {
        certificate: None,
        way: Some(Way {
            encrypted: false,
            sign_in: SignIn::Digest,
        }),
    };
    let basic = Script {
        challenge: Some("Basic realm=\"camera\""),
        ..Script::USUAL
    };
    for script in [basic, Script::USUAL] {
        let camera = Camera::new(script).await;
        let weaker = driver(&[]).connect(call, &target(&camera), &known).await;
        assert_eq!(code(weaker), "driver.auth.weaker");
    }
    let camera = Camera::new(basic).await;
    let new = Known::default();
    let connected = driver(&[]).connect(call, &target(&camera), &new).await;
    let warnings = connected.unwrap().warnings;
    assert_eq!(warnings[1].code(), "driver.open.password");
}

#[tokio::test]
async fn a_probe_says_what_it_found() {
    let camera = Camera::new(DIGEST).await;
    let (at, steps) = (at(), Steps::default());
    let call = Call {
        at: &at,
        limit: LONG,
        report: &steps,
    };
    let certainty = |probe| match probe {
        Probe::Yes { certainty, .. } => Some(certainty),
        Probe::No { .. } => None,
    };
    let right = target(&camera);
    let nobody = Target {
        login: None,
        ..right.clone()
    };
    for (path, target, expected) in [
        ("/large", &right, Certainty::Likely),
        ("/other", &right, Certainty::Possible),
        ("/large", &nobody, Certainty::Possible),
    ] {
        let probe = driver(&[path]).probe(call, target).await.unwrap();
        assert_eq!(certainty(probe), Some(expected), "{path}");
    }
    // A port nobody listens on any more.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let closed = Target {
        port: Some(port),
        login: None,
    };
    let probe = driver(&["/large"]).probe(call, &closed).await.unwrap();
    assert_eq!(certainty(probe), None);
}

/// Prepares and starts one stream over the first of `transports` that can be used.
async fn run(
    driver: RtspDriver,
    camera: &Camera,
    key: &str,
    transports: &[Transport],
) -> Result<Running, DriverError> {
    let (at, steps) = (at(), Steps::default());
    let call = Call {
        at: &at,
        limit: LONG,
        report: &steps,
    };
    let known = Known::default();
    let connected = driver.connect(call, &target(camera), &known).await?;
    let sink = Arc::new(Collector::default());
    let ready = connected.device.prepare(call, key, transports, sink).await;
    ready?.start(call).await
}

const USUAL: [Transport; 3] = [Transport::Tls, Transport::Udp, Transport::Tcp];

#[tokio::test]
async fn the_transport_in_use_is_told_and_why_it_changed() {
    let blocked = Script {
        udp: Udp::Blocked,
        ..Script::USUAL
    };
    let why = Some("driver.stream.udp_blocked");
    for (script, expected, why) in [
        (Script::USUAL, Transport::Udp, None),
        (blocked, Transport::Tcp, why),
    ] {
        let camera = Camera::new(script).await;
        let running = run(driver(&[]), &camera, "/", &USUAL).await.unwrap();
        assert_eq!(running.transport, expected);
        assert_eq!(running.changed.map(|fault| fault.code()), why);
    }
}

#[tokio::test]
async fn a_way_of_http_only_takes_nothing_else() {
    let camera = Camera::new(DIGEST).await;
    let through = || driver(&["/large"]).through_http(camera.port);
    let http = [Transport::Tcp, Transport::Http];
    let running = run(through(), &camera, "/large", &http).await.unwrap();
    assert_eq!(
        (running.transport, running.changed),
        (Transport::Http, None)
    );
    // Not one connection went around HTTP: connecting, then preparing.
    assert_eq!(camera.count("POST"), 2);
    let refused = run(through(), &camera, "/large", &USUAL).await;
    assert_eq!(code(refused), "driver.stream.transport_refused");
}

#[tokio::test]
async fn sound_and_metadata_are_streams_with_their_own_keys() {
    let camera = Camera::new(Script {
        more_tracks: true,
        ..Script::USUAL
    })
    .await;
    for (key, kind) in [
        ("/a", FrameKind::Video),
        ("/a#2", FrameKind::Sound),
        ("/a#3", FrameKind::Metadata),
    ] {
        let running = run(driver(&["/a"]), &camera, key, &USUAL).await.unwrap();
        assert_eq!(running.config.codec().kind(), kind, "{key}");
    }

    let (at, steps) = (at(), Steps::default());
    let call = Call {
        at: &at,
        limit: LONG,
        report: &steps,
    };
    let (driver, known) = (driver(&["/a"]), Known::default());
    let connected = driver.connect(call, &target(&camera), &known).await;
    let description = connected.unwrap().device.describe(call).await.unwrap();
    let sound = &description.microphones[0];
    assert_eq!(
        (sound.key.as_str(), sound.codec),
        ("/a#2", Some(Codec::G711U))
    );
    assert_eq!((sound.sample_rate, sound.channels), (Some(8_000), Some(1)));
    let metadata = &description.metadata[0];
    assert_eq!(metadata.codec, Some(Codec::OnvifMetadata));
    assert_eq!((metadata.sample_rate, metadata.channels), (None, None));
}
