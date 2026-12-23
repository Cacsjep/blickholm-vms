//! The driver, and `bh-onvif` below it, against a real camera, by hand only. It adds an event subscription to the camera
//! and changes nothing else, unless `BH_TEST_CAMERA_WRITE=1` is set: then it makes our own two
//! stream profiles and the one for metadata, and leaves them there.
//!
//! `cargo test -p bh-driver-onvif --locked --test camera -- --ignored --nocapture
//! --test-threads=1` with `BH_TEST_CAMERA` (host or `host:port`), `BH_TEST_CAMERA_USER` and
//! `BH_TEST_CAMERA_PASSWORD`. What it prints is about a real camera and goes into no file.

use std::env;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bh_driver::{
    At, Call, Connected, Device, DeviceEvent, Driver, DriverError, EventSink, Found, Known, Login,
    Report, Search, Session, Sink, Step, StepState, Take, Target, Transport, WantedProfiles,
    WantedStream,
};
use bh_driver_onvif::OnvifDriver;
use bh_media::Frame;
use bh_onvif::{Camera, Element, Service, USER, element};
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
    /// The beginning of the first one, for metadata.
    first: Mutex<Option<String>>,
    ended: Mutex<Option<String>>,
}

impl Sink for Counter {
    fn frame(&self, frame: Arc<Frame>) -> Take {
        if self.frames.fetch_add(1, Ordering::Relaxed) == 0
            && let Ok(mut first) = self.first.lock()
        {
            let text = String::from_utf8_lossy(frame.payload());
            *first = Some(text.chars().take(300).collect());
        }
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

/// Finds it only when it is in a network of this computer and `BH_TEST_CAMERA` is its address.
#[tokio::test]
#[ignore = "needs a real camera"]
async fn the_search_finds_it() {
    let Some((at, _)) = camera() else { return };
    let found = Mutex::new(Vec::new());
    let mut call = call(&at);
    call.limit = Duration::from_secs(5);
    let own = [0, 0, 0, 0].into();
    let hear = |one: Found| {
        println!("{one:?}");
        if let Ok(mut found) = found.lock() {
            found.push(one.address);
        }
    };
    let searched = OnvifDriver.discover(call, Search::Network { own }, &hear);
    searched.await.unwrap();
    assert!(found.lock().unwrap().contains(&at.address));
}

/// The same camera, asked without the driver.
async fn asked() -> Option<Camera> {
    let (at, target) = camera()?;
    let target = bh_onvif::Target {
        host: at.address,
        port: target.port,
        login: target.login,
        certificate: None,
        encrypted: false,
        before: None,
    };
    match Camera::connect(&target).await {
        Ok(camera) => Some(camera),
        Err(failure) => panic!("{failure} ({})", failure.detail),
    }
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

async fn ready(
    device: &dyn Device,
    at: &At,
    key: &str,
    transports: &[Transport],
) -> (Box<dyn Session>, Arc<Counter>) {
    let counter = Arc::new(Counter::default());
    let sink: Arc<dyn Sink> = counter.clone();
    match device.prepare(call(at), key, transports, sink).await {
        Ok(session) => (session, counter),
        Err(error) => panic!("{key}: {error} ({})", error.detail()),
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
        let begun = Instant::now();
        let (mut session, counter) = ready(&*device, &at, &stream.key, &transports).await;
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

fn may_write() -> bool {
    let may = env::var("BH_TEST_CAMERA_WRITE").as_deref() == Ok("1");
    if !may {
        println!("skipped: BH_TEST_CAMERA_WRITE is not 1");
    }
    may
}

/// Opening makes our profile for metadata in a camera that has none yet.
#[tokio::test]
#[ignore = "changes a real camera"]
async fn metadata_stream() {
    if !may_write() {
        return;
    }
    let Some((at, target)) = camera() else { return };
    let device = connect(&at, &target).await.unwrap().device;
    let description = device.describe(call(&at)).await.unwrap();
    println!("{:?} {:?}", description.microphones, description.metadata);
    let part = description.metadata.first().expect("no metadata");
    let (mut session, counter) = ready(&*device, &at, &part.key, &[Transport::Tcp]).await;
    session.start(call(&at)).await.unwrap();
    sleep(Duration::from_secs(10)).await;
    println!("{} frames", counter.frames.load(Ordering::Relaxed));
    println!("the first: {:?}", counter.first.lock().unwrap());
    assert_eq!(*counter.ended.lock().unwrap(), None);
}

#[tokio::test]
#[ignore = "changes a real camera"]
async fn our_own_profiles() {
    if !may_write() {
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

#[tokio::test]
#[ignore = "needs a real camera"]
async fn what_the_camera_is_and_streams() {
    let Some(camera) = asked().await else { return };
    println!("signed in with {}", camera.sign_in());
    println!("{:?}", camera.information());
    println!("{:?}", camera.scopes().await);
    match camera.clock().await {
        Ok(Some(clock)) => println!("its clock is off by {:?}", clock.difference()),
        other => println!("its clock: {other:?}"),
    }
    let profiles = camera.profiles().await.unwrap();
    assert!(!profiles.is_empty(), "the camera has no profile");
    for profile in &profiles {
        println!("profile {} \"{}\"", profile.token, profile.name);
        let Some(encoder) = &profile.encoder else {
            println!("  no video");
            continue;
        };
        let size = encoder.size.map(|size| size.to_string());
        println!(
            "  {} {}, {:?} pictures a second, a key frame each {:?} pictures (dynamic: {:?})",
            encoder.encoding,
            size.unwrap_or_else(|| "size not known".to_owned()),
            encoder.rate,
            encoder.gop,
            encoder.dynamic_gop,
        );
        match camera.stream_address(&profile.token, Transport::Tcp).await {
            Ok(address) => println!("  {address}"),
            Err(failure) => println!("  no address: {failure}"),
        }
    }
}

#[tokio::test]
#[ignore = "needs a real camera"]
async fn what_the_camera_reports() {
    let Some(camera) = asked().await else { return };
    let mut subscription = camera.subscribe(&[]).await.unwrap();
    println!("the camera does not have: {:?}", subscription.missing());
    let end = Instant::now() + LISTEN;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        // Ended in the middle of a wait, it only loses what would have come after the time.
        let Ok(events) = timeout(left, subscription.next()).await else {
            break;
        };
        for event in events.unwrap() {
            println!("{event:?}");
        }
    }
    subscription.end().await.unwrap();
}

/// As it came, without namespaces. Answers about media hold no login.
fn show(one: &Element, depth: usize) {
    let mut line = format!("{}{}", "  ".repeat(depth), one.name);
    for (name, value) in &one.attributes {
        line += &format!(" {name}={value:?}");
    }
    if let Some(text) = &one.text {
        line += &format!(": {text}");
    }
    println!("{line}");
    one.children.iter().for_each(|child| show(child, depth + 1));
}

/// Asks and prints; what fails is printed too.
async fn raw(camera: &Camera, service: Service, name: &'static str, inside: String) {
    println!("--- {name} {inside}");
    match camera.call(service, name, inside, USER).await {
        Ok(answer) => show(&answer, 0),
        Err(failure) => println!("{failure}\n{}", failure.detail),
    }
}

#[tokio::test]
#[ignore = "needs a real camera"]
async fn raw_encoder_facts() {
    let Some(camera) = asked().await else { return };
    let profiles = camera.profiles().await.unwrap();
    let (service, instances, inside) = if camera.uses_media1() {
        let instances = "GetGuaranteedNumberOfVideoEncoderInstances";
        (Service::Media1, instances, String::new())
    } else {
        let instances = "GetVideoEncoderInstances";
        (Service::Media2, instances, element("q:Type", "All"))
    };
    raw(&camera, service, "GetProfiles", inside).await;
    let sources = profiles.iter().filter_map(|one| one.source.as_ref());
    let mut sources: Vec<&str> = sources.map(|one| one.configuration.as_str()).collect();
    sources.sort_unstable();
    sources.dedup();
    for source in sources {
        let inside = element("q:ConfigurationToken", source);
        raw(&camera, service, instances, inside).await;
    }
    let ask = "GetVideoEncoderConfigurations";
    raw(&camera, service, ask, String::new()).await;
    let ask = "GetVideoEncoderConfigurationOptions";
    raw(&camera, service, ask, String::new()).await;
    let encoders = profiles.iter().filter_map(|one| one.encoder.as_ref());
    let mut encoders: Vec<&str> = encoders.map(|one| one.token.as_str()).collect();
    encoders.sort_unstable();
    encoders.dedup();
    for encoder in encoders {
        let inside = element("q:ConfigurationToken", encoder);
        raw(&camera, service, ask, inside).await;
    }
}
