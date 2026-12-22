//! A device that is reached inside TLS.

use super::*;

const TLS: [Transport; 2] = [Transport::Tls, Transport::Https];

fn call<'a>(at: &'a At, steps: &'a Steps) -> Call<'a> {
    Call {
        at,
        limit: LONG,
        report: steps,
    }
}

#[tokio::test]
async fn everything_goes_inside_tls_and_the_certificate_is_told() {
    let camera = Camera::secure(DIGEST).await;
    let (at, steps) = (at(), Steps::default());
    let call = call(&at, &steps);
    let driver = driver(&["/large"]).through_tls(camera.port);
    // The first contact, and then with what was remembered.
    let mut known = Known::default();
    for _ in 0..2 {
        let connected = driver.connect(call, &target(&camera), &known).await;
        let connected = connected.unwrap();
        assert_eq!(connected.certificate.as_ref(), camera.certificate());
        assert!(connected.way.encrypted);
        assert!(connected.warnings.is_empty());
        let device = connected.device;
        device.health(call).await.unwrap();
        let sink = Arc::new(Collector::default());
        let ready = device.prepare(call, "/large", &TLS, sink).await;
        let running = ready.unwrap().start(call).await.unwrap();
        assert_eq!((running.transport, running.changed), (Transport::Tls, None));

        let open = [Transport::Udp, Transport::Tcp, Transport::Http];
        let sink = Arc::new(Collector::default());
        let refused = device.prepare(call, "/large", &open, sink).await;
        assert_eq!(code(refused), "driver.stream.transport_refused");
        known = Known {
            certificate: connected.certificate,
            way: Some(connected.way),
        };
    }
}

#[tokio::test]
async fn another_certificate_or_none_ends_it_before_the_login() {
    let (at, steps) = (at(), Steps::default());
    let call = call(&at, &steps);
    let known = Known {
        certificate: Some(Fingerprint::parse(&"ab".repeat(32)).unwrap()),
        way: None,
    };
    for (camera, expected) in [
        (Camera::secure(DIGEST).await, "driver.tls.changed"),
        (Camera::new(DIGEST).await, "driver.tls.lost"),
    ] {
        let driver = driver(&["/large"]).through_tls(camera.port);
        let refused = driver.connect(call, &target(&camera), &known).await;
        assert_eq!(code(refused), expected);
        assert!(camera.methods().is_empty());
    }
}

/// The certificate of the first contact holds for the streams of the device, too.
#[tokio::test]
async fn a_stream_is_not_taken_from_another_device() {
    let camera = Camera::secure(DIGEST).await;
    let (at, steps) = (at(), Steps::default());
    let call = call(&at, &steps);
    let known = Known::default();
    let target = target(&camera);
    let mut place = Place::new(&target, encrypted_at(camera.port), &known);
    place.certificate = Some(Fingerprint::parse(&"ab".repeat(32)).unwrap());
    let device = RtspDevice::new(place, Arc::new(["/large".to_owned()]));
    let sink = Arc::new(Collector::default());
    let refused = bh_driver::Device::prepare(&device, call, "/large", &TLS, sink).await;
    assert_eq!(code(refused), "driver.tls.changed");
    assert!(camera.methods().is_empty());
}

/// As most cameras are: RTSPS is off, and HTTPS carries the video.
#[tokio::test]
async fn a_camera_with_https_only_gives_its_streams_through_it() {
    let camera = Camera::secure(DIGEST).await;
    let (at, steps) = (at(), Steps::default());
    let call = call(&at, &steps);
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let https = Transport::Https;
    let secure = bh_rtsp::Transport::Secure { port };
    let tunnel = bh_rtsp::Transport::Https { port: camera.port };
    let driver = RtspDriver {
        through: Through::Tls([secure, tunnel]),
        ..driver(&["/large"])
    };
    let known = Known::default();
    let connected = driver.connect(call, &target(&camera), &known).await;
    let connected = connected.unwrap();
    assert_eq!(connected.certificate.as_ref(), camera.certificate());
    let sink = Arc::new(Collector::default());
    let ready = connected.device.prepare(call, "/large", &TLS, sink).await;
    let running = ready.unwrap().start(call).await.unwrap();
    assert_eq!(running.transport, https);
}

#[test]
fn the_port_says_which_encrypted_way_is_first() {
    use bh_rtsp::Transport::{Https, Secure};
    for (port, expected) in [
        (322, [Secure { port: 322 }, Https { port: 443 }]),
        (443, [Https { port: 443 }, Secure { port: 322 }]),
        (8443, [Secure { port: 8443 }, Https { port: 8443 }]),
    ] {
        let through = encrypted_at(port);
        assert_eq!(through, Through::Tls(expected));
        let [first, second] = expected;
        assert_eq!(through.starting_with(first), through);
        let turned = Through::Tls([second, first]);
        assert_eq!(through.starting_with(second), turned);
    }
}

/// A person set the transport back from `secure`. That is no attack, so it is done, and said.
#[tokio::test]
async fn a_device_that_was_encrypted_is_asked_openly_when_it_is_set_so() {
    let camera = Camera::new(DIGEST).await;
    let (at, steps) = (at(), Steps::default());
    let call = call(&at, &steps);
    let way = |sign_in| Way {
        encrypted: true,
        sign_in,
    };
    let known = Known {
        certificate: Fingerprint::parse(&"ab".repeat(32)).ok(),
        way: Some(way(SignIn::Digest)),
    };
    for (through, transport) in [
        (Through::Open, Transport::Udp),
        (Through::Open, Transport::Tcp),
        (Through::Http(camera.port), Transport::Http),
    ] {
        let driver = RtspDriver {
            through,
            ..driver(&["/large"])
        };
        let connected = driver.connect(call, &target(&camera), &known).await;
        let connected = connected.unwrap();
        assert!(!connected.way.encrypted);
        assert_eq!(connected.certificate, None);
        assert_eq!(connected.warnings[0].code(), "driver.open.video");
        let sink = Arc::new(Collector::default());
        let asked = [transport];
        let ready = connected.device.prepare(call, "/large", &asked, sink);
        let running = ready.await.unwrap().start(call).await.unwrap();
        assert_eq!(running.transport, transport);
    }

    // A weaker sign-in is nothing a person set.
    let basic = Camera::new(Script {
        challenge: Some("Basic realm=\"camera\""),
        ..Script::USUAL
    })
    .await;
    let weaker = driver(&[]).connect(call, &target(&basic), &known).await;
    assert_eq!(code(weaker), "driver.auth.weaker");
}
