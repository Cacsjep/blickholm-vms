//! Our own client against the simulated camera.

use std::sync::Mutex;
use std::time::Duration;

use bh_driver::{At, DriverError, Login, Sink, Take};
use bh_media::{Codec, Format, Frame};
use bh_rtsp::{Limits, RtspUrl, Session, Target, Transport, connect};
use tokio::time::sleep;

use super::*;

const LONG: Duration = Duration::from_secs(5);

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

impl Collector {
    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    async fn until(&self, count: usize) {
        for _ in 0..1_000 {
            if self.count() >= count {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("{} of {count} frames came", self.count());
    }
}

fn login(password: &str) -> Login {
    Login {
        user: "vms".to_owned(),
        password: password.to_owned(),
    }
}

async fn camera(motion_every: Option<Duration>) -> Camera {
    let options = Options {
        port: 0,
        login: login("a password"),
        motion_every,
    };
    start(options).await.unwrap()
}

fn target(camera: &Camera, password: &str, transport: Transport) -> Target {
    Target {
        url: RtspUrl::new("127.0.0.1", camera.port, PATH).unwrap(),
        login: Some(login(password)),
        before: None,
        transport,
        limits: Limits::default(),
        at: At {
            server: "rec-1".to_owned(),
            driver: "rtsp".to_owned(),
            address: "127.0.0.1".to_owned(),
            device: None,
            log: "the log".to_owned(),
        },
        stream: "the stream".to_owned(),
    }
}

async fn ready(camera: &Camera, transport: Transport) -> (Session, Arc<Collector>) {
    let target = target(camera, "a password", transport);
    let described = connect(target).await.unwrap();
    let track = described.video().unwrap();
    let sink = Arc::new(Collector::default());
    let to = Arc::clone(&sink);
    (described.prepare(&track, to).await.unwrap(), sink)
}

#[tokio::test]
async fn it_is_started_paused_and_started_again() {
    let camera = camera(None).await;
    for transport in [Transport::Udp, Transport::Tcp] {
        let (mut session, sink) = ready(&camera, transport).await;
        let started = session.start(LONG).await.unwrap();
        assert_eq!(started.config.codec(), Codec::H264);
        let Format::Picture(size) = started.config.format() else {
            panic!("no picture");
        };
        assert_eq!((size.width(), size.height()), (WIDTH, HEIGHT));
        sink.until(12).await;
        session.pause().await.unwrap();
        let before = sink.count();
        sleep(Duration::from_millis(300)).await;
        assert_eq!(sink.count(), before);

        session.start(LONG).await.unwrap();
        sink.until(before + 2).await;
        assert!(sink.0.lock().unwrap()[before].is_key_frame());
        assert_eq!(session.transport().transport, transport);
        assert_eq!(session.counts().lost_packets, 0);
        session.end().await;
    }
}

#[tokio::test]
async fn frames_grow_when_something_moves() {
    let camera = camera(Some(Duration::from_secs(1))).await;
    let (mut session, sink) = ready(&camera, Transport::Tcp).await;
    session.start(LONG).await.unwrap();
    // More than two seconds: a whole phase of each kind is in it.
    sink.until(25).await;
    let frames = sink.0.lock().unwrap().clone();
    let between = frames.iter().filter(|frame| !frame.is_key_frame());
    let sizes: Vec<usize> = between.map(|frame| frame.payload().len()).collect();
    let small = sizes.iter().filter(|size| **size < 30).count();
    let large = sizes.iter().filter(|size| **size > 4_000).count();
    assert!(small >= 5 && large >= 5, "{sizes:?}");
    assert_eq!(small + large, sizes.len());
}

#[tokio::test]
async fn a_wrong_login_or_path_is_refused() {
    let camera = camera(None).await;
    let wrong = target(&camera, "another", Transport::Tcp);
    let refused = connect(wrong).await.err().unwrap();
    assert_eq!(refused.fault().code(), "driver.auth.wrong_password");
    let mut elsewhere = target(&camera, "a password", Transport::Tcp);
    elsewhere.url = RtspUrl::new("127.0.0.1", camera.port, "/other").unwrap();
    let refused = connect(elsewhere).await.err().unwrap();
    assert_eq!(refused.fault().code(), "driver.stream.address_wrong");
}
