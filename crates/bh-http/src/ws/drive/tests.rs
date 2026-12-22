//! Over a pipe in memory: against bytes written by hand, and both sides against each other.

use tokio::io::{DuplexStream, duplex};

use super::super::{ClosedBy, SendError, code};
use super::*;

const WAIT: Duration = Duration::from_secs(5);

/// A running side of a connection.
fn side(io: DuplexStream, role: Role, limits: Limits) -> WebSocket {
    let (socket, driver) = open(io, role, limits);
    socket.driven_by(driver)
}

fn pair(limits: Limits) -> (WebSocket, WebSocket) {
    let (one, two) = duplex(1024);
    (
        side(one, Role::Client, limits),
        side(two, Role::Server, limits),
    )
}

fn text(text: &str) -> Message {
    Message::Text(text.to_owned())
}

/// Reads this many bytes.
async fn bytes(from: &mut DuplexStream, size: usize) -> Vec<u8> {
    let mut read = vec![0; size];
    let whole = timeout(WAIT, from.read_exact(&mut read)).await;
    whole.unwrap().unwrap();
    read
}

#[tokio::test]
async fn a_ping_is_answered_and_silence_ends_the_connection() {
    let (mut raw, io) = duplex(1024);
    let limits = Limits {
        idle: Duration::from_millis(100),
        ..Limits::default()
    };
    let mut socket = side(io, Role::Server, limits);
    // "?" under a mask of zeros.
    raw.write_all(&[0x89, 0x81, 0, 0, 0, 0, b'?'])
        .await
        .unwrap();
    assert_eq!(bytes(&mut raw, 3).await, [0x8a, 0x01, b'?']);
    assert_eq!(bytes(&mut raw, 2).await, [0x89, 0x00]);
    let closed = timeout(WAIT, socket.receive()).await.unwrap().unwrap_err();
    assert_eq!((closed.code, closed.by), (code::BROKEN, ClosedBy::Nobody));
}

#[tokio::test]
async fn a_broken_rule_is_told_to_the_other_side() {
    let (mut raw, io) = duplex(1024);
    let mut socket = side(io, Role::Server, Limits::default());
    raw.write_all(&[0x81, 0x01, b'a']).await.unwrap();
    let head = bytes(&mut raw, 4).await;
    assert_eq!((head[0], &head[2..]), (0x88, &[0x03, 0xea][..]));
    // The stream ends behind the reason.
    let mut reason = String::new();
    let end = timeout(WAIT, raw.read_to_string(&mut reason)).await;
    assert_eq!(end.unwrap().unwrap(), usize::from(head[1]) - 2);
    drop(raw);
    let closed = timeout(WAIT, socket.receive()).await.unwrap().unwrap_err();
    assert_eq!((closed.code, closed.by), (code::PROTOCOL, ClosedBy::Us));
    assert_eq!(closed.reason, reason);
}

#[tokio::test]
async fn what_waits_goes_before_the_goodbye() {
    let (client, mut server) = pair(Limits::default());
    for number in 0..20 {
        client.send(text(&number.to_string())).await.unwrap();
    }
    let sender = client.sender();
    let closing = tokio::spawn(client.close(4000, "done"));
    for number in 0..20 {
        assert_eq!(server.receive().await, Ok(text(&number.to_string())));
    }
    let closed = server.receive().await.unwrap_err();
    assert_eq!((closed.code, closed.by), (4000, ClosedBy::Them));
    assert_eq!(closed.reason, "done");
    // The same again, and no more waiting for messages.
    assert_eq!(server.receive().await, Err(closed));
    let own = timeout(WAIT, closing).await.unwrap().unwrap();
    assert_eq!((own.code, own.by), (4000, ClosedBy::Us));
    assert_eq!(sender.try_send(text("late")), Err(SendError::Closed));
}

#[tokio::test]
async fn a_slow_reader_is_noticed_and_nothing_queued_is_lost() {
    let limits = Limits {
        queue: 10_000,
        ..Limits::default()
    };
    let (mut client, server) = pair(limits);
    let frame = |number: u8| Message::Binary(vec![number; 900]);
    let mut queued: u8 = 0;
    let refused = loop {
        match server.try_send(frame(queued)) {
            Ok(()) => queued += 1,
            Err(refused) => break refused,
        }
        // Lets the driver write what the pipe takes.
        tokio::task::yield_now().await;
    };
    assert_eq!(refused, SendError::Behind);
    // The queue, the pipe and what the client holds, not more.
    assert!((10..20).contains(&queued), "{queued}");

    // `send` waits instead until the reader goes on.
    let waiting = server.sender();
    let last = frame(queued);
    let sent = tokio::spawn(async move { waiting.send(last).await });
    for number in 0..=queued {
        let next = timeout(WAIT, client.receive()).await.unwrap();
        assert_eq!(next, Ok(frame(number)));
    }
    assert_eq!(sent.await.unwrap(), Ok(()));
    assert_eq!(server.try_send(frame(0)), Ok(()));
}

#[tokio::test]
async fn a_message_over_the_limit_closes_with_its_code() {
    let limits = Limits {
        message: 5000,
        ..Limits::default()
    };
    let (mut client, mut server) = pair(limits);
    let large = Message::Binary(vec![7; 5000]);
    client.send(large.clone()).await.unwrap();
    assert_eq!(server.receive().await, Ok(large));
    client.send(Message::Binary(vec![7; 5001])).await.unwrap();
    let (at_server, at_client) = timeout(WAIT, async {
        tokio::join!(server.receive(), client.receive())
    })
    .await
    .unwrap();
    let (at_server, at_client) = (at_server.unwrap_err(), at_client.unwrap_err());
    assert_eq!(
        (at_server.code, at_server.by),
        (code::TOO_LARGE, ClosedBy::Us)
    );
    assert_eq!(
        (at_client.code, at_client.by),
        (code::TOO_LARGE, ClosedBy::Them)
    );
}

#[tokio::test]
async fn a_dropped_side_is_a_break_at_the_other() {
    let (client, mut server) = pair(Limits::default());
    drop(client);
    let closed = timeout(WAIT, server.receive()).await.unwrap().unwrap_err();
    assert_eq!((closed.code, closed.by), (code::BROKEN, ClosedBy::Nobody));
}
