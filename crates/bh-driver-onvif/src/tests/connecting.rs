//! Finding a camera, signing in to it, what it has, and its video.

use std::sync::atomic::{AtomicU32, Ordering};

use bh_driver::{Fault, Session};
use bh_rtsp::TrackKind;
use bh_tls::{Identity, load_or_create};
use tokio::net::TcpSocket;

use super::*;
use crate::session::{Asked, StreamSession, Through};

#[tokio::test]
async fn a_camera_from_connecting_to_its_frames() {
    let video = bh_fake_camera::Camera::new(Script::USUAL).await;
    let fake = Fake::new(|port| usual(port, video.port)).await;
    let at = at();
    let connected = connected(&fake, &at).await;
    assert_eq!(connected.way.sign_in, SignIn::None);
    let codes: Vec<&str> = connected.warnings.iter().map(|one| one.code()).collect();
    assert_eq!(codes, ["driver.open.control", "driver.open.video"]);

    let device = connected.device;
    let description = device.describe(call(&at)).await.unwrap();
    assert_eq!(description.maker.as_deref(), Some("Maker"));
    assert_eq!(description.model.as_deref(), Some("M1"));
    assert_eq!(description.outputs[0].key, "output:r1");
    let sensor = &description.sensors[0];
    assert_eq!((sensor.key.as_str(), sensor.ptz), ("sensor:0", false));
    // Ours comes first.
    let keys: Vec<&str> = sensor.streams.iter().map(|one| one.key.as_str()).collect();
    assert_eq!(keys, ["p2", "p1"]);
    let roles: Vec<_> = sensor.streams.iter().map(|one| one.role).collect();
    assert_eq!(roles, [Some(bh_driver::StreamRole::Small), None]);
    let large = &sensor.streams[1];
    assert_eq!((large.codec, large.gop), (Some(Codec::H264), Some(25)));
    assert_eq!(large.size.unwrap().to_string(), "1920 x 1080");
    let missing: Vec<Function> = description.missing.iter().map(|one| one.function).collect();
    assert_eq!(
        missing,
        [Function::Sound, Function::Metadata, Function::Ptz]
    );
    assert!(device.ptz().is_none());

    // The camera names another host, another port and a path of its own.
    let sink = Arc::new(Collector::default());
    let to: Arc<dyn Sink> = sink.clone();
    let refused = device.prepare(call(&at), "p1", &[Transport::Http], Arc::clone(&to));
    assert_eq!(code(refused.await), "driver.stream.transport_refused");
    let transports = [Transport::Http, Transport::Tcp];
    let mut session = device
        .prepare(call(&at), "p1", &transports, to)
        .await
        .unwrap();
    let running = session.start(call(&at)).await.unwrap();
    assert_eq!(running.transport, Transport::Tcp);
    assert!(sink.frames.lock().unwrap()[0].is_key_frame());
    let way = session.key_frame(call(&at)).await.unwrap();
    assert_eq!(way.to_string(), "ONVIF");
    session.pause(call(&at)).await.unwrap();
    assert!(session.start_facts().last.is_some());
}

#[tokio::test]
async fn a_camera_without_key_frames_by_onvif_is_asked_by_rtcp() {
    let video = bh_fake_camera::Camera::new(Script::USUAL).await;
    let fake = Fake::new(|port| {
        let mut answers = usual(port, video.port);
        answers.retain(|(name, _, _)| *name != "SetSynchronizationPoint");
        answers
    })
    .await;
    let at = at();
    let device = connected(&fake, &at).await.device;
    let sink = Arc::new(Collector::default());
    let ready = device.prepare(call(&at), "p1", &[Transport::Tcp], sink);
    let mut session = ready.await.unwrap();
    session.start(call(&at)).await.unwrap();
    for _ in 0..2 {
        let way = session.key_frame(call(&at)).await.unwrap();
        assert_eq!(way.to_string(), "RTCP");
    }
    // It is not asked again for what it does not know.
    assert!(fake.count("SetSynchronizationPoint") <= 1);
}

#[tokio::test]
async fn a_device_known_with_encryption_is_not_asked_without() {
    let fake = Fake::new(|port| usual(port, 1)).await;
    let at = at();
    let target = Target {
        port: Some(fake.port),
        login: None,
    };
    let known = Known {
        certificate: None,
        way: Some(Way {
            encrypted: true,
            sign_in: SignIn::Digest,
        }),
    };
    let connecting = OnvifDriver.connect(call(&at), &target, &known);
    let error = connecting.await.err().unwrap();
    assert_eq!(error.fault().code(), "driver.tls.lost");
    assert_eq!(error.step(), Step::Secure);
    assert_eq!(fake.count(""), 0);
}

/// A certificate of its own for each call.
fn identity() -> Identity {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("bh-driver-onvif-{}-{number}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let made = load_or_create(&folder, &["camera.example".to_owned()]);
    std::fs::remove_dir_all(&folder).unwrap();
    made.unwrap()
}

#[tokio::test]
async fn over_https_the_certificate_is_handed_out_and_compared() {
    let own = identity();
    let acceptor = Acceptor::new(&own).unwrap();
    let fake = Fake::over(Some(acceptor), |port| usual(port, 1)).await;
    let at = at();
    let connected = connected(&fake, &at).await;
    assert!(connected.way.encrypted);
    assert_eq!(connected.certificate.as_ref(), Some(own.fingerprint()));
    // The video is not encrypted yet, and that is said.
    let codes: Vec<&str> = connected.warnings.iter().map(|one| one.code()).collect();
    assert_eq!(codes, ["driver.open.video"]);
    connected.device.describe(call(&at)).await.unwrap();

    let target = Target {
        port: Some(fake.port),
        login: None,
    };
    let known = Known {
        certificate: Some(identity().fingerprint().clone()),
        way: Some(connected.way),
    };
    let asked = fake.count("");
    let error = OnvifDriver.connect(call(&at), &target, &known).await;
    let error = error.err().unwrap();
    assert_eq!(error.fault().code(), "driver.tls.changed");
    assert_eq!(error.step(), Step::Secure);
    let sentence = error.to_string();
    assert!(sentence.contains(&own.fingerprint().to_string()));
    assert_eq!(fake.count(""), asked);
}

#[tokio::test]
async fn a_probe_tells_a_camera_from_a_web_server() {
    let fake = Fake::new(|port| usual(port, 1)).await;
    let at = at();
    let mut target = Target {
        port: Some(fake.port),
        login: None,
    };
    let probe = OnvifDriver.probe(call(&at), &target).await.unwrap();
    assert!(matches!(probe, Probe::Yes { .. }), "{probe:?}");

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    target.port = Some(listener.local_addr().unwrap().port());
    let server: JoinHandle<()> = tokio::spawn(async move {
        loop {
            let (mut stream, _) = next_question(&listener, None).await;
            let answer = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    let probe = OnvifDriver.probe(call(&at), &target).await.unwrap();
    assert!(matches!(probe, Probe::No { .. }), "{probe:?}");
    server.abort();
}

/// The usual camera, but its address for a stream is one for encrypted RTSP.
fn with_secure_video(port: u16, rtsp: u16) -> Answers {
    let mut answers = usual(port, rtsp);
    for (_, _, inside) in &mut answers {
        *inside = inside.replace("rtsp://", "rtsps://");
    }
    answers
}

#[tokio::test]
async fn an_encrypted_stream_keeps_the_certificate_of_the_first_contact() {
    let video = bh_fake_camera::Camera::secure(Script::USUAL).await;
    let fake = Fake::new(|port| with_secure_video(port, video.port)).await;
    let at = at();
    let device = connected(&fake, &at).await.device;
    for _ in 0..2 {
        let sink = Arc::new(Collector::default());
        let to: Arc<dyn Sink> = sink.clone();
        let ready = device.prepare(call(&at), "p1", &[Transport::Tls], to);
        let mut session = ready.await.unwrap();
        let running = session.start(call(&at)).await.unwrap();
        assert_eq!(running.transport, Transport::Tls);
        assert!(sink.frames.lock().unwrap()[0].is_key_frame());
    }
}

#[tokio::test]
async fn another_certificate_for_the_video_is_refused_with_both() {
    let own = identity();
    let acceptor = Acceptor::new(&own).unwrap();
    let video = bh_fake_camera::Camera::secure(Script::USUAL).await;
    let fake = Fake::over(Some(acceptor), |port| with_secure_video(port, video.port)).await;
    let at = at();
    let device = connected(&fake, &at).await.device;
    let sink = Arc::new(Collector::default());
    // The open transport behind it is not taken instead.
    let transports = [Transport::Tls, Transport::Tcp];
    let refused = device.prepare(call(&at), "p1", &transports, sink).await;
    let error = refused.err().unwrap();
    let shown = video.certificate().unwrap().clone();
    let expected = own.fingerprint().clone();
    assert_eq!(*error.fault(), Fault::TlsChanged { expected, shown });
    // The device answers HTTPS, so the address is asked for as that of the tunnel.
    assert_eq!(fake.count("<q:Protocol>RtspOverHttp</q:Protocol>"), 1);
}

#[tokio::test]
async fn without_rtsps_the_video_comes_through_the_tunnel() {
    let video = bh_fake_camera::Camera::secure(Script::USUAL).await;
    let fake = Fake::new(|port| usual(port, video.port)).await;
    let target = bh_onvif::Target {
        host: "127.0.0.1".to_owned(),
        port: Some(fake.port),
        login: None,
        certificate: None,
        encrypted: false,
        before: None,
    };
    let camera = bh_onvif::Camera::connect(&target).await.unwrap();
    // Held, it refuses every connection.
    let closed = TcpSocket::new_v4().unwrap();
    closed.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let secure = bh_rtsp::Transport::Secure {
        port: closed.local_addr().unwrap().port(),
    };
    let https = bh_rtsp::Transport::Https { port: video.port };
    let at = at();
    // The second time the way that worked goes first.
    for worked in [None, Some(https)] {
        let asked = Asked {
            profile: "p1".to_owned(),
            kind: TrackKind::Video,
            address: "rtsp://127.0.0.1/large".to_owned(),
            through: Through::Encrypted {
                ways: [secure, https],
                worked,
            },
            name: "Main".to_owned(),
            login: None,
            before: None,
            certificate: video.certificate().cloned(),
        };
        let sink = Arc::new(Collector::default());
        let to: Arc<dyn Sink> = sink.clone();
        let ready = StreamSession::prepare(call(&at), &camera, asked, to).await;
        let (mut session, shown) = ready.unwrap();
        assert_eq!(shown.transport, https);
        assert_eq!(shown.certificate.as_ref(), video.certificate());
        let running = session.start(call(&at)).await.unwrap();
        assert_eq!(running.transport, Transport::Https);
        assert!(sink.frames.lock().unwrap()[0].is_key_frame());
    }
}
