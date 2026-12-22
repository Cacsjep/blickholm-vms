//! The driver against a real camera, by hand only. It adds an event subscription to the camera
//! and changes nothing else, unless `BH_TEST_CAMERA_WRITE=1` is set: then it makes our own two
//! stream profiles and leaves them there.
//!
//! `cargo test -p bh-driver-onvif --locked --test camera -- --ignored --nocapture
//! --test-threads=1` with `BH_TEST_CAMERA` (host or `host:port`), `BH_TEST_CAMERA_USER` and
//! `BH_TEST_CAMERA_PASSWORD`. What it prints is about a real camera and goes into no file.

use std::env;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bh_driver::{
    At, Call, Connected, DeviceEvent, Driver, DriverError, EventSink, Known, Login, Report, Sink,
    Step, StepState, Take, Target, Transport, WantedProfiles, WantedStream,
};
use bh_driver_onvif::OnvifDriver;
use bh_media::Frame;
use tokio::time::{sleep, timeout};

const LIMIT: Duration = Duration::from_secs(20);
const LISTEN: Duration = Duration::from_secs(30);

struct Printed;

impl Report for Printed {
    fn step(&self, step: Step, state: StepState) {
        println!("step {step}: {state:?}");
    }
}

impl EventSink for Printed {
    fn event(&self, event: DeviceEvent) {
        println!("event {event:?}");
    }
}

#[derive(Default)]
struct Counter {
    frames: AtomicUsize,
    key_frames: AtomicUsize,
    ended: Mutex<Option<String>>,
}

impl Sink for Counter {
    fn frame(&self, frame: Arc<Frame>) -> Take {
        self.frames.fetch_add(1, Ordering::Relaxed);
        if frame.is_key_frame() {
            self.key_frames.fetch_add(1, Ordering::Relaxed);
        }
        Take::Taken
    }

    fn ended(&self, reason: DriverError) {
        if let Ok(mut ended) = self.ended.lock() {
            *ended = Some(format!("{reason} ({})", reason.detail()));
        }
    }
}

/// `None` without the variables: the test then says that it was skipped.
fn camera() -> Option<(At, Target)> {
    let Ok(address) = env::var("BH_TEST_CAMERA") else {
        println!("skipped: BH_TEST_CAMERA is not set");
        return None;
    };
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) => (host.to_owned(), port.parse().ok()),
        None => (address, None),
    };
    let login = env::var("BH_TEST_CAMERA_USER").ok().map(|user| Login {
        user,
        password: env::var("BH_TEST_CAMERA_PASSWORD").unwrap_or_default(),
    });
    let at = At {
        server: "test".to_owned(),
        driver: "onvif".to_owned(),
        address: host,
        device: None,
        log: "this output".to_owned(),
    };
    Some((at, Target { port, login }))
}

fn call(at: &At) -> Call<'_> {
    Call {
        at,
        limit: LIMIT,
        report: &Printed,
    }
}

async fn connect(at: &At, target: &Target) -> Result<Connected, DriverError> {
    let known = Known::default();
    let connected = OnvifDriver.connect(call(at), target, &known).await?;
    println!("way: {:?}", connected.way);
    println!("certificate: {:?}", connected.certificate);
    println!("warnings: {:?}", connected.warnings);
    Ok(connected)
}

#[tokio::test]
#[ignore = "needs a real camera"]
async fn what_it_is_and_every_stream() {
    let Some((at, target)) = camera() else { return };
    println!("{:?}", OnvifDriver.probe(call(&at), &target).await);
    let device = connect(&at, &target).await.unwrap().device;
    let description = device.describe(call(&at)).await.unwrap();
    println!("{description:#?}");
    device.health(call(&at)).await.unwrap();
    if let Some(clock) = device.clock() {
        println!("clock: {:?}", clock.read(call(&at)).await);
    }
    for sensor in &description.sensors {
        if let Some(settings) = device.settings() {
            let read = settings.read(call(&at), Some(&sensor.key)).await;
            println!("settings of {}: {read:#?}", sensor.key);
        }
        if let Some(ptz) = device.ptz().filter(|_| sensor.ptz) {
            println!("presets: {:?}", ptz.presets(call(&at), &sensor.key).await);
        }
        for stream in &sensor.streams {
            if let Some(settings) = device.settings() {
                let read = settings.read(call(&at), Some(&stream.key)).await;
                println!("settings of {}: {read:#?}", stream.name);
            }
            let counter = Arc::new(Counter::default());
            let sink: Arc<dyn Sink> = counter.clone();
            let ready = device.prepare(call(&at), &stream.key, &[Transport::Tcp], sink);
            let mut session = match ready.await {
                Ok(session) => session,
                Err(error) => {
                    println!("{}: {error} ({})", stream.name, error.detail());
                    continue;
                }
            };
            let running = session.start(call(&at)).await.unwrap();
            println!("{}: {:?}", stream.name, session.start_facts());
            println!("{}: {:?}", stream.name, running.config.format());
            sleep(Duration::from_secs(1)).await;
            println!("a key frame by {:?}", session.key_frame(call(&at)).await);
            sleep(Duration::from_secs(1)).await;
            session.pause(call(&at)).await.unwrap();
            session.start(call(&at)).await.unwrap();
            println!(
                "{} frames, {} of them key frames; second start: {:?}",
                counter.frames.load(Ordering::Relaxed),
                counter.key_frames.load(Ordering::Relaxed),
                session.start_facts(),
            );
            assert_eq!(*counter.ended.lock().unwrap(), None);
        }
    }
}

/// The port of the variable counts only when it is one for HTTPS: without one, 443 is tried.
#[tokio::test]
#[ignore = "needs a real camera"]
async fn over_https() {
    let Some((at, mut target)) = camera() else {
        return;
    };
    if matches!(target.port, None | Some(80)) {
        target.port = Some(443);
    }
    let connected = match connect(&at, &target).await {
        Ok(connected) => connected,
        Err(error) => panic!(
            "no HTTPS: {error} ({:?}, {})",
            error.fault(),
            error.detail()
        ),
    };
    assert!(connected.way.encrypted, "it was reached without TLS");
    let description = connected.device.describe(call(&at)).await.unwrap();
    println!("{:?} {:?}", description.maker, description.model);
    // The second time it has to show the same one.
    let known = Known {
        certificate: connected.certificate,
        way: Some(connected.way),
    };
    let again = OnvifDriver.connect(call(&at), &target, &known);
    println!("again: {:?}", again.await.unwrap().way);
    // Without a port it finds HTTPS by itself.
    target.port = None;
    let found = connect(&at, &target).await.unwrap();
    assert_eq!(found.certificate, known.certificate);
    if let Some(events) = found.device.events() {
        let watching = events.watch(call(&at), &[], &Printed);
        if let Ok(ended) = timeout(Duration::from_secs(5), watching).await {
            ended.unwrap();
        }
    }
}

/// Our large stream, or the first one where we made none. The second start shows whether the way
/// that worked is remembered.
#[tokio::test]
#[ignore = "needs a real camera"]
async fn encrypted_video() {
    let Some((at, target)) = camera() else { return };
    let device = connect(&at, &target).await.unwrap().device;
    let description = device.describe(call(&at)).await.unwrap();
    let streams = description.sensors.iter().flat_map(|one| &one.streams);
    let streams: Vec<_> = streams.collect();
    let is_ours = |name: &str| name.starts_with("Blickholm ") && name.ends_with(" large");
    let ours = streams.iter().find(|stream| is_ours(&stream.name));
    let stream = ours.or(streams.first()).expect("the camera has no stream");
    let transports = [Transport::Tls, Transport::Https];
    for _ in 0..2 {
        let counter = Arc::new(Counter::default());
        let sink: Arc<dyn Sink> = counter.clone();
        let begun = Instant::now();
        let ready = device.prepare(call(&at), &stream.key, &transports, sink);
        let mut session = match ready.await {
            Ok(session) => session,
            Err(error) => panic!("{}: {error} ({})", stream.name, error.detail()),
        };
        println!("{}: ready after {:?}", stream.name, begun.elapsed());
        let running = session.start(call(&at)).await.unwrap();
        println!("it came over {}", running.transport);
        println!("first frame: {:?}", session.start_facts());
        assert!(matches!(
            running.transport,
            Transport::Tls | Transport::Https
        ));
        sleep(Duration::from_secs(2)).await;
        println!("{} frames", counter.frames.load(Ordering::Relaxed));
        assert_eq!(*counter.ended.lock().unwrap(), None);
        session.pause(call(&at)).await.unwrap();
    }
}

#[tokio::test]
#[ignore = "needs a real camera"]
async fn what_it_reports() {
    let Some((at, target)) = camera() else { return };
    let device = connect(&at, &target).await.unwrap().device;
    let Some(events) = device.events() else {
        println!("the camera has no events");
        return;
    };
    let watching = events.watch(call(&at), &[], &Printed);
    // Only an end before the time is over is a failure.
    if let Ok(ended) = timeout(LISTEN, watching).await {
        ended.unwrap();
    }
}

#[tokio::test]
#[ignore = "changes a real camera"]
async fn our_own_profiles() {
    if env::var("BH_TEST_CAMERA_WRITE").as_deref() != Ok("1") {
        println!("skipped: BH_TEST_CAMERA_WRITE is not 1");
        return;
    }
    let Some((at, target)) = camera() else { return };
    let device = connect(&at, &target).await.unwrap().device;
    let description = device.describe(call(&at)).await.unwrap();
    let settings = device.settings().unwrap();
    for sensor in &description.sensors {
        let wanted = WantedProfiles {
            sensor: sensor.key.clone(),
            large: WantedStream::default(),
            small: WantedStream::default(),
        };
        let made = settings.create_profiles(call(&at), &wanted).await.unwrap();
        println!("{}: {made:#?}", sensor.key);
    }
    let description = device.describe(call(&at)).await.unwrap();
    println!("{:#?}", description.sensors);
}
