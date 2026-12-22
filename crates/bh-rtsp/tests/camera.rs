//! Against a real camera, by hand only. The address and the login come from the environment:
//! `BH_TEST_CAMERA` (host or host:port), `BH_TEST_CAMERA_USER`, `BH_TEST_CAMERA_PASSWORD` and,
//! when it is no Axis, `BH_TEST_CAMERA_PATH`; `BH_TEST_CAMERA_TRANSPORT` is `udp` (also when it is
//! missing), `tcp` or `http` (port 80); `BH_TEST_CAMERA_SECURE_PORT` and
//! `BH_TEST_CAMERA_HTTPS_PORT` when encrypted RTSP is not at port 322, or HTTPS not at 443.
//! Neither is ever written anywhere, nor printed.
//!
//! `cargo test -p bh-rtsp --locked --test camera -- --ignored --nocapture`

use std::error::Error;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bh_driver::{At, DriverError, Login, Sink, Take};
use bh_media::Frame;
use bh_rtsp::{
    HTTPS_PORT, Limits, RtspUrl, SECURE_PORT, Session, Target, TrackKind, Transport, connect,
    connect_encrypted,
};
use tokio::sync::mpsc;
use tokio::time::timeout;

const AXIS: &str = "/axis-media/media.amp";
const FRAMES: usize = 50;
const LIMIT: Duration = Duration::from_secs(20);

type Outcome<T> = Result<T, Box<dyn Error>>;

struct ToChannel(mpsc::Sender<Arc<Frame>>);

impl Sink for ToChannel {
    fn frame(&self, frame: Arc<Frame>) -> Take {
        match self.0.try_send(frame) {
            Ok(()) => Take::Taken,
            Err(_) => Take::Refused,
        }
    }

    fn ended(&self, reason: DriverError) {
        println!("ended: {} ({reason})", reason.fault().code());
    }
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn transport() -> Outcome<Transport> {
    match variable("BH_TEST_CAMERA_TRANSPORT").as_deref() {
        None | Some("udp") => Ok(Transport::Udp),
        Some("tcp") => Ok(Transport::Tcp),
        Some("http") => Ok(Transport::Http { port: 80 }),
        Some(other) => Err(format!("no transport is called {other}").into()),
    }
}

/// `None`, and a line that says so, when no camera is named.
fn target() -> Outcome<Option<Target>> {
    let Some(host) = variable("BH_TEST_CAMERA") else {
        println!("skipped: BH_TEST_CAMERA is not set");
        return Ok(None);
    };
    let path = variable("BH_TEST_CAMERA_PATH").unwrap_or_else(|| AXIS.to_owned());
    let login = variable("BH_TEST_CAMERA_USER").map(|user| Login {
        user,
        password: variable("BH_TEST_CAMERA_PASSWORD").unwrap_or_default(),
    });
    Ok(Some(Target {
        url: RtspUrl::parse(&format!("rtsp://{host}{path}"))?,
        login,
        before: None,
        transport: transport()?,
        limits: Limits::default(),
        at: At {
            server: "test".to_owned(),
            driver: "rtsp".to_owned(),
            address: "the camera".to_owned(),
            device: None,
            log: "this output".to_owned(),
        },
        stream: "the stream".to_owned(),
    }))
}

/// Starts, takes the frames and prints what they are like.
async fn watch(session: &mut Session, frames: &mut mpsc::Receiver<Arc<Frame>>) -> Outcome<()> {
    // What was sent before the pause is not of this start.
    while frames.try_recv().is_ok() {}
    let way = session.start_way();
    let started = session.start(LIMIT).await?;
    println!(
        "first frame after {} ms, way of starting: {way:?}",
        started.first_frame.as_millis()
    );
    let mut key_frames = Vec::new();
    let mut last = None;
    for number in 0..FRAMES {
        let frame = timeout(LIMIT, frames.recv()).await?.ok_or("ended")?;
        if number == 0 {
            println!("{}, {:?}", frame.codec(), frame.config().format());
            assert!(frame.is_key_frame(), "the first frame is no key frame");
        }
        if frame.is_key_frame() {
            key_frames.push((number, frame.media_time().micros()));
        }
        last = Some(frame.media_time().micros());
    }
    println!("{FRAMES} frames, key frames (number, microseconds): {key_frames:?}");
    for pair in key_frames.windows(2) {
        if let [(first, from), (second, to)] = pair {
            println!(
                "key frame distance: {} frames, {} ms",
                second - first,
                to.saturating_sub(*from) / 1_000
            );
        }
    }
    if let (Some((_, first)), Some(last)) = (key_frames.first(), last) {
        println!("all of it: {} ms", last.saturating_sub(*first) / 1_000);
    }
    println!("{:?}", session.counts());
    Ok(())
}

#[tokio::test]
#[ignore = "needs a real camera, named by BH_TEST_CAMERA"]
async fn describe_start_pause_and_start_again() -> Outcome<()> {
    let Some(target) = target()? else {
        return Ok(());
    };
    let began = Instant::now();
    let described = connect(target).await?;
    println!(
        "described after {} ms, signed in with {}",
        began.elapsed().as_millis(),
        described.sign_in()
    );
    for track in described.tracks() {
        println!(
            "track: {:?} {}, {:?}, configuration in the description: {}",
            track.kind,
            track.encoding,
            track.clock_rate,
            track.config.is_some()
        );
    }
    let (sender, mut frames) = mpsc::channel(500);
    let track = described.video()?;
    let mut session = described
        .prepare(&track, Arc::new(ToChannel(sender)))
        .await?;
    println!("ready after {} ms", began.elapsed().as_millis());
    println!("transport: {:?}", session.transport());
    for _ in 0..2 {
        watch(&mut session, &mut frames).await?;
        let pausing = Instant::now();
        session.pause().await?;
        println!("paused after {} ms", pausing.elapsed().as_millis());
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    session.end().await;
    Ok(())
}

#[tokio::test]
#[ignore = "needs a real camera, named by BH_TEST_CAMERA"]
async fn a_ready_session_outlives_its_timeout() -> Outcome<()> {
    let Some(target) = target()? else {
        return Ok(());
    };
    let (sender, mut frames) = mpsc::channel(500);
    let described = connect(target).await?;
    let track = described.video()?;
    let mut session = described
        .prepare(&track, Arc::new(ToChannel(sender)))
        .await?;
    tokio::time::sleep(Duration::from_secs(150)).await;
    watch(&mut session, &mut frames).await?;
    session.end().await;
    Ok(())
}

/// Every other stream the camera describes and we take: sound and metadata.
#[tokio::test]
#[ignore = "needs a real camera, named by BH_TEST_CAMERA"]
async fn sound_and_metadata_come_too() -> Outcome<()> {
    let Some(target) = target()? else {
        return Ok(());
    };
    let described = connect(target.clone()).await?;
    let tracks = described.tracks().to_vec();
    for track in tracks {
        println!("{:?} {} {:?}", track.kind, track.encoding, track.codec);
        if !track.is_supported() || track.kind == TrackKind::Video {
            continue;
        }
        let (sender, mut frames) = mpsc::channel(500);
        let described = connect(target.clone()).await?;
        let mut session = described
            .prepare(&track, Arc::new(ToChannel(sender)))
            .await?;
        session.start(LIMIT).await?;
        // Metadata may stay away as long as nothing happens in the picture.
        match timeout(LIMIT, frames.recv()).await {
            Ok(Some(frame)) => println!("{:?}, {} bytes", frame.kind(), frame.payload().len()),
            _ => println!("nothing came"),
        }
        session.end().await;
    }
    Ok(())
}

/// Encrypted RTSP, by RTSPS or else through HTTPS: the first contact, then again with the
/// certificate that was remembered and the way that worked. The fingerprint is not printed.
#[tokio::test]
#[ignore = "needs a real camera, named by BH_TEST_CAMERA"]
async fn secure() -> Outcome<()> {
    let Some(target) = target()? else {
        return Ok(());
    };
    let port = |name, usual| variable(name).map_or(Ok(usual), |port| port.parse::<u16>());
    let secure = port("BH_TEST_CAMERA_SECURE_PORT", SECURE_PORT)?;
    let https = port("BH_TEST_CAMERA_HTTPS_PORT", HTTPS_PORT)?;
    let mut ways = vec![
        Transport::Secure { port: secure },
        Transport::Https { port: https },
    ];
    let mut remembered = None;
    for contact in ["first contact", "with the remembered certificate"] {
        let began = Instant::now();
        let described = match connect_encrypted(target.clone(), &ways, remembered.as_ref()).await {
            Ok(described) => described,
            Err(refused) => {
                println!("{contact}: {}", refused.fault().code());
                return Err(refused.into());
            }
        };
        println!("{contact}: {} ms", began.elapsed().as_millis());
        println!("the way that worked: {:?}", described.transport());
        ways.sort_by_key(|way| *way != described.transport());
        remembered = described.certificate().cloned();
        let (sender, mut frames) = mpsc::channel(500);
        let track = described.video()?;
        let mut session = described
            .prepare(&track, Arc::new(ToChannel(sender)))
            .await?;
        println!("transport: {:?}", session.transport());
        watch(&mut session, &mut frames).await?;
        session.end().await;
    }
    Ok(())
}
