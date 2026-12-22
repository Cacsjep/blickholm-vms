//! Whole sessions against a camera on this computer, over TCP.

mod secure;
mod tracks;
mod transports;

use std::sync::Mutex;

use bh_driver::{At, Take};
use bh_media::{Frame, StartPoint};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::time::sleep;

use super::*;
use crate::target::Limits;
use crate::testing::camera::{Camera, Pause, Script, Sends, login};
use crate::transport::Transport;
use crate::url::RtspUrl;

const DIGEST: &str = "Digest realm=\"camera\", nonce=\"abc\"";
const LONG: Duration = Duration::from_secs(5);
const SHORT: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Collector {
    frames: Mutex<Vec<Arc<Frame>>>,
    ended: Mutex<Option<DriverError>>,
}

impl Sink for Collector {
    fn frame(&self, frame: Arc<Frame>) -> Take {
        self.frames.lock().unwrap().push(frame);
        Take::Taken
    }

    fn ended(&self, reason: DriverError) {
        assert!(self.ended.lock().unwrap().replace(reason).is_none());
    }
}

impl Collector {
    fn starts(&self) -> Vec<StartPoint> {
        let frames = self.frames.lock().unwrap();
        frames.iter().map(|frame| frame.start()).collect()
    }

    fn ended_with(&self) -> Option<&'static str> {
        let ended = self.ended.lock().unwrap();
        ended.as_ref().map(|error| error.fault().code())
    }
}

fn target(port: u16) -> Target {
    Target {
        url: RtspUrl::new("127.0.0.1", port, "/live").unwrap(),
        login: Some(login()),
        before: None,
        transport: Transport::Tcp,
        limits: Limits {
            connect: LONG,
            answer: LONG,
            silence: LONG,
        },
        at: At {
            server: "rec-1".to_owned(),
            driver: "rtsp".to_owned(),
            address: "127.0.0.1".to_owned(),
            device: None,
            log: "the log".to_owned(),
        },
        stream: "Large".to_owned(),
    }
}

async fn ready(target: Target) -> (Session, Arc<Collector>) {
    let sink = Arc::new(Collector::default());
    let described = connect(target).await.unwrap();
    let track = described.video().unwrap();
    let to = Arc::clone(&sink);
    (described.prepare(&track, to).await.unwrap(), sink)
}

async fn until(what: impl Fn() -> bool) {
    for _ in 0..1_000 {
        if what() {
            return;
        }
        sleep(Duration::from_millis(5)).await;
    }
    panic!("it did not come");
}

fn code<T>(result: Result<T, DriverError>) -> &'static str {
    result.map_or_else(|error| error.fault().code(), |_| "ok")
}

#[tokio::test]
async fn a_session_is_made_ready_started_paused_and_ended() {
    let camera = Camera::new(Script {
        challenge: Some(DIGEST),
        ..Script::default()
    })
    .await;
    let described = connect(target(camera.port)).await.unwrap();
    assert_eq!(described.sign_in(), SignIn::Digest);
    assert_eq!(described.tracks().len(), 1);
    let track = described.video().unwrap();
    let sink = Arc::new(Collector::default());
    let to = Arc::clone(&sink);
    let mut session = described.prepare(&track, to).await.unwrap();
    let asked = ["OPTIONS", "DESCRIBE", "DESCRIBE", "SETUP", "PLAY", "PAUSE"];
    assert_eq!(camera.methods(), asked);
    assert_eq!(session.start_way(), StartWay::Play);
    assert!(sink.starts().is_empty());

    let started = session.start(LONG).await.unwrap();
    assert_eq!(started.config.parameter_sets().len(), 2);
    until(|| sink.starts().len() > 7).await;
    session.pause().await.unwrap();
    let before = sink.starts().len();
    assert_eq!(sink.starts()[0], StartPoint::Clean);
    assert_eq!(sink.starts()[1], StartPoint::No);
    sleep(SHORT).await;
    assert_eq!(sink.starts().len(), before);
    assert_eq!(session.counts().frames, before as u64);

    session.start(LONG).await.unwrap();
    until(|| sink.starts().len() > before).await;
    assert_eq!(sink.starts()[before], StartPoint::Clean);
    session.end().await;
    assert_eq!(camera.methods().last().unwrap(), "TEARDOWN");
    assert_eq!(sink.ended_with(), None);
}

#[tokio::test]
async fn without_pause_the_session_is_set_up_anew() {
    for pause in [Pause::Refused, Pause::Closes] {
        let camera = Camera::new(Script {
            pause,
            challenge: Some(DIGEST),
            ..Script::default()
        })
        .await;
        let (mut session, sink) = ready(target(camera.port)).await;
        assert_eq!(session.start_way(), StartWay::Setup);
        assert_eq!(camera.count("PAUSE"), 1);
        let set_up = camera.count("SETUP");
        session.start(LONG).await.unwrap();
        session.pause().await.unwrap();
        assert_eq!(camera.count("PAUSE"), 1);
        assert_eq!(camera.count("SETUP"), set_up + 1);
        session.start(LONG).await.unwrap();
        assert_eq!(sink.ended_with(), None);
    }
}

#[tokio::test]
async fn a_camera_that_does_not_know_pause_is_not_asked() {
    let camera = Camera::new(Script {
        public: "OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN",
        ..Script::default()
    })
    .await;
    let (session, _) = ready(target(camera.port)).await;
    assert_eq!(session.start_way(), StartWay::Setup);
    assert_eq!(camera.methods(), ["OPTIONS", "DESCRIBE", "SETUP"]);
    drop(session);
    until(|| camera.count("TEARDOWN") == 1).await;
}

#[tokio::test]
async fn a_start_without_a_ready_session() {
    let camera = Camera::new(Script::default()).await;
    let sink = Arc::new(Collector::default());
    let described = connect(target(camera.port)).await.unwrap();
    let track = described.video().unwrap();
    let to = Arc::clone(&sink);
    let (_session, _) = described.start(&track, to, LONG).await.unwrap();
    assert_eq!(camera.methods(), ["OPTIONS", "DESCRIBE", "SETUP", "PLAY"]);
    assert_eq!(sink.starts()[0], StartPoint::Clean);
}

#[tokio::test]
async fn a_ready_session_is_kept_alive() {
    let camera = Camera::new(Script {
        timeout: 1,
        refuses: Some(("GET_PARAMETER", "501 Not Implemented")),
        ..Script::default()
    })
    .await;
    let (mut session, sink) = ready(target(camera.port)).await;
    // The first one is refused, so the other way is taken at once and from then on.
    until(|| camera.count("OPTIONS") == 3).await;
    assert_eq!(camera.count("GET_PARAMETER"), 1);
    assert_eq!(camera.count("RR"), 0);
    session.start(LONG).await.unwrap();
    until(|| camera.count("RR") > 0).await;
    assert_eq!(sink.ended_with(), None);
}

#[tokio::test]
async fn a_stream_in_the_middle_of_a_gop_is_asked_for_a_key_frame() {
    let camera = Camera::new(Script {
        sends: Sends::OnRequest,
        ..Script::default()
    })
    .await;
    let (mut session, sink) = ready(target(camera.port)).await;
    session.start(LONG).await.unwrap();
    assert_eq!(sink.starts()[0], StartPoint::Clean);
    assert_eq!(camera.count("PLI"), 1);
    assert!(session.counts().left_out > 0);
    session.key_frame().await.unwrap();
    until(|| camera.count("PLI") == 2).await;
    session.pause().await.unwrap();
    assert_eq!(code(session.key_frame().await), "driver.internal");
}

#[tokio::test]
async fn a_start_without_a_picture_leaves_the_session_ready() {
    let camera = Camera::new(Script {
        sends: Sends::Nothing,
        ..Script::default()
    })
    .await;
    let (mut session, sink) = ready(target(camera.port)).await;
    for pauses in [2, 3] {
        let failed = session.start(SHORT).await;
        assert_eq!(code(failed), "driver.timeout.first_frame");
        until(|| camera.count("PAUSE") == pauses).await;
    }
    assert_eq!(sink.ended_with(), None);
}

#[tokio::test]
async fn a_start_nobody_waits_for_is_taken_back() {
    let camera = Camera::new(Script {
        sends: Sends::Nothing,
        ..Script::default()
    })
    .await;
    let (mut session, _) = ready(target(camera.port)).await;
    let dropped = timeout(SHORT, session.start(SHORT * 3)).await;
    assert!(dropped.is_err());
    until(|| camera.count("PAUSE") == 2).await;
}

#[tokio::test]
async fn a_refused_start_says_why() {
    let camera = Camera::new(Script {
        public: "OPTIONS",
        refuses: Some(("PLAY", "503 Service Unavailable")),
        ..Script::default()
    })
    .await;
    let (mut session, sink) = ready(target(camera.port)).await;
    assert_eq!(code(session.start(LONG).await), "driver.device.busy");
    assert_eq!(code(session.pause().await), "ok");
    assert_eq!(sink.ended_with(), None);
}

#[tokio::test]
async fn a_lost_session_is_told_once() {
    let camera = Camera::new(Script {
        pause: Pause::ClosesLater,
        ..Script::default()
    })
    .await;
    let (mut session, sink) = ready(target(camera.port)).await;
    until(|| sink.ended_with().is_some()).await;
    assert_eq!(sink.ended_with(), Some("driver.stream.ready_lost"));
    for _ in 0..2 {
        assert_eq!(code(session.start(LONG).await), "driver.stream.ready_lost");
    }
}

#[tokio::test]
async fn a_silent_stream_is_over() {
    let camera = Camera::new(Script {
        sends: Sends::One,
        ..Script::default()
    })
    .await;
    let mut target = target(camera.port);
    target.limits.silence = SHORT;
    let (mut session, sink) = ready(target).await;
    session.start(LONG).await.unwrap();
    until(|| sink.ended_with().is_some()).await;
    assert_eq!(sink.ended_with(), Some("driver.stream.stopped"));
    assert_eq!(code(session.pause().await), "driver.stream.stopped");
}

#[tokio::test]
async fn basic_is_taken_and_told() {
    let camera = Camera::new(Script {
        challenge: Some("Basic realm=\"camera\""),
        ..Script::default()
    })
    .await;
    let described = connect(target(camera.port)).await.unwrap();
    assert_eq!(described.sign_in(), SignIn::Basic);
    let mut known = target(camera.port);
    known.before = Some(SignIn::Digest);
    assert_eq!(code(connect(known).await), "driver.auth.weaker");
}

#[tokio::test]
async fn what_the_camera_refuses_has_its_code() {
    let camera = Camera::new(Script {
        challenge: Some(DIGEST),
        ..Script::default()
    })
    .await;
    let mut wrong = target(camera.port);
    if let Some(login) = &mut wrong.login {
        login.password = "secret-word".to_owned();
    }
    let shown = format!("{wrong:?}");
    let error = connect(wrong).await.err().unwrap();
    assert_eq!(error.fault().code(), "driver.auth.wrong_password");
    assert_eq!(error.step(), Step::SignIn);
    assert_eq!(camera.count("DESCRIBE"), 2);
    assert!(!format!("{shown} {error} {error:?}").contains("secret-word"));

    let mut nobody = target(camera.port);
    nobody.login = None;
    assert_eq!(code(connect(nobody).await), "driver.auth.missing");

    let camera = Camera::new(Script {
        refuses: Some(("DESCRIBE", "404 Not Found")),
        ..Script::default()
    })
    .await;
    let missing = connect(target(camera.port)).await;
    assert_eq!(code(missing), "driver.stream.address_wrong");
}

#[tokio::test]
async fn what_is_no_camera_has_its_code() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let other = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        let web = b"HTTP/1.1 400 Bad Request\r\n\r\n";
        stream.write_all(web).await.unwrap();
        // The second one says nothing at all.
        let second = listener.accept().await.unwrap();
        sleep(SHORT * 3).await;
        drop((stream, second));
    };
    let asking = async {
        assert_eq!(code(connect(target(port)).await), "driver.protocol.other");
        let mut hasty = target(port);
        hasty.limits.answer = SHORT;
        assert_eq!(code(connect(hasty).await), "driver.timeout.read");
    };
    tokio::join!(other, asking);
    drop(listener);
    let closed = connect(target(port)).await;
    assert_eq!(code(closed), "driver.net.port_closed");
}
