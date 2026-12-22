//! Finding a camera, signing in to it, what it has, and its video.

use super::*;

#[tokio::test]
async fn a_camera_from_connecting_to_its_frames() {
    let video = bh_rtsp::testing::camera::Camera::new(Script::USUAL).await;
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
    let refused = device.prepare(call(&at), "p1", &[Transport::Tls], Arc::clone(&to));
    assert_eq!(code(refused.await), "driver.stream.transport_refused");
    let transports = [Transport::Tls, Transport::Tcp];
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
    let video = bh_rtsp::testing::camera::Camera::new(Script::USUAL).await;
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
    assert_eq!(code(connecting.await), "driver.tls.refused");
    assert_eq!(fake.count(""), 0);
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
    let server = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            read_question(&mut stream).await;
            let answer = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    let probe = OnvifDriver.probe(call(&at), &target).await.unwrap();
    assert!(matches!(probe, Probe::No { .. }), "{probe:?}");
    server.abort();
}
