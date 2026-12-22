//! `bh-onvif` against a real camera, by hand only. It reads and listens; nothing in the camera
//! is changed.
//!
//! `cargo test -p bh-driver-onvif --locked --test onvif -- --ignored --nocapture
//! --test-threads=1` with `BH_TEST_CAMERA` (host or `host:port`), `BH_TEST_CAMERA_USER` and
//! `BH_TEST_CAMERA_PASSWORD`. What it prints is about a real camera and goes into no file.

use std::env;
use std::time::{Duration, Instant};

use bh_driver::{Login, Transport};
use bh_onvif::{Camera, Element, Service, Target, USER, element};
use tokio::time::timeout;

const LISTEN: Duration = Duration::from_secs(30);

/// `None` without the variables: the test then says that it was skipped.
fn target() -> Option<Target> {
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
    Some(Target {
        host,
        port,
        login,
        certificate: None,
        encrypted: false,
        before: None,
    })
}

#[tokio::test]
#[ignore = "needs a real camera"]
async fn what_the_camera_is_and_streams() {
    let Some(target) = target() else { return };
    let camera = Camera::connect(&target).await.unwrap();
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
    let Some(target) = target() else { return };
    let camera = Camera::connect(&target).await.unwrap();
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
    let Some(target) = target() else { return };
    let camera = Camera::connect(&target).await.unwrap();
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
