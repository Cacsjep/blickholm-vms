//! The ways the frames come, and the change from UDP to TCP.

use super::*;
use crate::testing::camera::Udp;

fn over(transport: Transport, port: u16) -> Target {
    Target {
        transport,
        ..target(port)
    }
}

fn changed(session: &Session) -> Option<&'static str> {
    let in_use = session.transport();
    in_use.changed.map(|fault| fault.code())
}

#[tokio::test]
async fn frames_come_over_udp_in_their_order() {
    for udp in [Udp::Works, Udp::Swaps] {
        let camera = Camera::new(Script {
            udp,
            challenge: Some(DIGEST),
            ..Script::default()
        })
        .await;
        let (mut session, sink) = ready(over(Transport::Udp, camera.port)).await;
        assert_eq!(session.transport().transport, Transport::Udp);
        assert_eq!(changed(&session), None);
        for _ in 0..2 {
            let before = sink.starts().len();
            session.start(LONG).await.unwrap();
            until(|| sink.starts().len() > before + 7).await;
            session.pause().await.unwrap();
            assert_eq!(sink.starts()[before], StartPoint::Clean);
            let count = sink.starts().len();
            sleep(SHORT).await;
            assert_eq!(sink.starts().len(), count);
        }
        assert_eq!(session.counts().lost_packets, 0);
        // Each start opened the way for the packets.
        assert!(camera.count("HOLE") >= 3);
        assert_eq!(sink.ended_with(), None);
    }
}

#[tokio::test]
async fn a_key_frame_is_asked_for_over_udp() {
    let camera = Camera::new(Script {
        sends: Sends::OnRequest,
        ..Script::default()
    })
    .await;
    let (mut session, _) = ready(over(Transport::Udp, camera.port)).await;
    session.start(LONG).await.unwrap();
    assert!(camera.count("PLI") > 0);
    assert_eq!(session.transport().transport, Transport::Udp);
}

#[tokio::test]
async fn blocked_udp_becomes_tcp_while_the_session_is_made_ready() {
    let camera = Camera::new(Script {
        udp: Udp::Blocked,
        ..Script::default()
    })
    .await;
    let (mut session, sink) = ready(over(Transport::Udp, camera.port)).await;
    assert_eq!(session.transport().transport, Transport::Tcp);
    assert_eq!(changed(&session), Some("driver.stream.udp_blocked"));
    session.start(LONG).await.unwrap();
    assert_eq!(sink.starts()[0], StartPoint::Clean);
    assert_eq!(camera.count("SETUP"), 2);
}

#[tokio::test]
async fn blocked_udp_becomes_tcp_within_a_start() {
    let camera = Camera::new(Script {
        udp: Udp::Blocked,
        public: "OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN",
        ..Script::default()
    })
    .await;
    // Without PAUSE nothing was started before, so nobody could know.
    let (mut session, sink) = ready(over(Transport::Udp, camera.port)).await;
    assert_eq!(session.transport().transport, Transport::Udp);
    session.start(LONG).await.unwrap();
    assert_eq!(session.transport().transport, Transport::Tcp);
    assert_eq!(changed(&session), Some("driver.stream.udp_blocked"));
    // It stays that way.
    session.pause().await.unwrap();
    session.start(LONG).await.unwrap();
    assert_eq!(session.transport().transport, Transport::Tcp);
    assert_eq!(sink.ended_with(), None);
}

#[tokio::test]
async fn refused_udp_becomes_tcp_at_once() {
    let camera = Camera::new(Script {
        udp: Udp::Refused,
        ..Script::default()
    })
    .await;
    let (mut session, _) = ready(over(Transport::Udp, camera.port)).await;
    assert_eq!(changed(&session), Some("driver.stream.transport_refused"));
    session.start(LONG).await.unwrap();
    assert_eq!(session.transport().transport, Transport::Tcp);
}

#[tokio::test]
async fn everything_goes_through_http() {
    for challenge in [None, Some(DIGEST)] {
        let camera = Camera::new(Script {
            challenge,
            ..Script::default()
        })
        .await;
        let http = Transport::Http { port: camera.port };
        let (mut session, sink) = ready(over(http, camera.port)).await;
        assert_eq!(session.transport().transport, http);
        for _ in 0..2 {
            session.start(LONG).await.unwrap();
            session.pause().await.unwrap();
        }
        assert_eq!(sink.starts()[0], StartPoint::Clean);
        assert_eq!(camera.count("POST"), 1);
        assert_eq!(camera.count("GET"), if challenge.is_some() { 2 } else { 1 });
        session.end().await;
        assert_eq!(camera.methods().last().unwrap(), "TEARDOWN");
    }
}

#[tokio::test]
async fn http_that_does_not_carry_rtsp_has_its_code() {
    let camera = Camera::new(Script {
        refuses: Some(("GET", "404 Not Found")),
        ..Script::default()
    })
    .await;
    let http = Transport::Http { port: camera.port };
    let refused = connect(over(http, camera.port)).await;
    assert_eq!(code(refused), "driver.protocol.other");

    let camera = Camera::new(Script {
        challenge: Some(DIGEST),
        ..Script::default()
    })
    .await;
    let http = Transport::Http { port: camera.port };
    let mut wrong = over(http, camera.port);
    if let Some(login) = &mut wrong.login {
        login.password = "secret-word".to_owned();
    }
    assert_eq!(code(connect(wrong).await), "driver.auth.wrong_password");
}

#[tokio::test]
async fn encrypted_rtsp_is_a_gap_with_a_name() {
    let error = connect(over(Transport::Secure, 1)).await.err().unwrap();
    assert!(error.to_string().contains("not built yet"), "{error}");
}
