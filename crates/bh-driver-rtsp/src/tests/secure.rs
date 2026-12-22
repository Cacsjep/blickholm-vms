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
    let mut place = Place::new(&target, Through::Tls(camera.port), &known);
    place.certificate = Some(Fingerprint::parse(&"ab".repeat(32)).unwrap());
    let device = RtspDevice::new(place, Arc::new(["/large".to_owned()]));
    let sink = Arc::new(Collector::default());
    let refused = bh_driver::Device::prepare(&device, call, "/large", &TLS, sink).await;
    assert_eq!(code(refused), "driver.tls.changed");
    assert!(camera.methods().is_empty());
}

#[test]
fn a_device_known_as_encrypted_is_never_asked_openly() {
    let target = Target::default();
    let certificate = Fingerprint::parse(&"ab".repeat(32)).ok();
    let way = |encrypted| {
        Some(Way {
            encrypted,
            sign_in: SignIn::Digest,
        })
    };
    let usual = Through::Tls(SECURE_PORT);
    for (certificate, way, set, expected) in [
        (certificate, None, Through::Open, usual),
        (None, way(true), Through::Http(80), usual),
        (None, way(true), Through::Tls(8322), Through::Tls(8322)),
        (None, way(false), Through::Open, Through::Open),
        (None, None, Through::Http(80), Through::Http(80)),
    ] {
        let place = Place::new(&target, set, &Known { certificate, way });
        assert_eq!(place.through, expected);
    }
}
