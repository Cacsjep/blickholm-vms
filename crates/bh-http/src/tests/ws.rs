//! WebSockets over TLS on the loopback address: a router, the client, and two joined.

use std::sync::Arc;
use std::time::Duration;

use bh_tls::{Acceptor, Connector, Trust};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::https::{Made, raw};
use crate::ws::{ClosedBy, Joined, Limits, Message, WebSocket, code, join};
use crate::{Access, Client, ClientError, Method, Request, Response, Router, serve_https};

const WAIT: Duration = Duration::from_secs(10);
/// Enough for the large message of these tests.
const LIMITS: Limits = Limits {
    message: 6 * 1024 * 1024,
    queue: 1024 * 1024,
    idle: Duration::from_secs(20),
};

/// A service with these routes, and a client with an identity of its own.
struct Service {
    addr: String,
    client: Client,
    connector: Connector,
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
    _made: (Made, Made),
}

impl Service {
    async fn start(router: Router) -> Self {
        let made = (Made::new(), Made::new());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let (stop, stopped) = oneshot::channel::<()>();
        let acceptor = Acceptor::new(&made.0.identity).unwrap();
        let stopped = async move {
            let _ = stopped.await;
        };
        let connector = Connector::new(&made.1.identity).unwrap();
        Self {
            addr,
            client: Client::new(connector.clone()),
            connector,
            stop,
            task: tokio::spawn(serve_https(listener, acceptor, Arc::new(router), stopped)),
            _made: made,
        }
    }

    async fn open(&self, path: &str) -> Result<WebSocket, ClientError> {
        let trust = Trust::FirstContact;
        let opened = self.client.websocket(&self.addr, path, &trust, LIMITS);
        opened.await.map(|(socket, _)| socket)
    }
}

/// Sends everything back until it is told to end.
async fn echo(request: Request, mut socket: WebSocket) {
    assert!(request.caller().fingerprint().is_some());
    let greeting = request.value("name").unwrap_or("").to_owned();
    socket.send(Message::Text(greeting)).await.unwrap();
    while let Ok(message) = socket.receive().await {
        if message == Message::Text("end".to_owned()) {
            socket.close(4001, "as asked").await;
            return;
        }
        if socket.send(message).await.is_err() {
            return;
        }
    }
}

async fn nothing(_: Request, _: WebSocket) {}

async fn broken(_: Request, _: WebSocket) {
    panic!("on purpose")
}

fn echoes() -> Router {
    let mut router = Router::new();
    router
        .websocket("/echo/{name}", Access::Peer, "Echoes.", LIMITS, echo)
        .websocket("/broken", Access::Peer, "Panics.", LIMITS, broken)
        .websocket("/nothing", Access::Peer, "Ends.", LIMITS, nothing)
        .websocket("/local", Access::Local, "Local.", LIMITS, nothing)
        .websocket("/user", Access::User, "User.", LIMITS, nothing)
        .route(Method::Get, "/plain", Access::Open, "Plain.", |_| async {
            Response::empty()
        });
    router
}

/// The greeting, a text and a large message there and back.
async fn talk(socket: &mut WebSocket) {
    let text = |text: &str| Message::Text(text.to_owned());
    assert_eq!(socket.receive().await, Ok(text("one")));
    let large: Vec<u8> = (0..5_000_000_u32).map(|n| n.to_le_bytes()[0]).collect();
    for message in [text("Grüße"), Message::Binary(large), text("")] {
        socket.send(message.clone()).await.unwrap();
        // Not `assert_eq!`, which would print five million numbers.
        assert!(socket.receive().await == Ok(message));
    }
}

#[tokio::test]
async fn messages_go_there_and_back_and_each_side_can_close() {
    let service = Service::start(echoes()).await;
    let work = async {
        let mut socket = service.open("/echo/one").await.unwrap();
        talk(&mut socket).await;
        let own = socket.close(code::NORMAL, "").await;
        assert_eq!((own.code, own.by), (code::NORMAL, ClosedBy::Us));

        let mut socket = service.open("/echo/one").await.unwrap();
        talk(&mut socket).await;
        socket.send(Message::Text("end".to_owned())).await.unwrap();
        let closed = socket.receive().await.unwrap_err();
        assert_eq!((closed.code, closed.by), (4001, ClosedBy::Them));
        assert_eq!(closed.reason, "as asked");

        for (path, expected) in [("/nothing", code::NORMAL), ("/broken", code::FAILED)] {
            let mut socket = service.open(path).await.unwrap();
            let closed = socket.receive().await.unwrap_err();
            assert_eq!((closed.code, closed.by), (expected, ClosedBy::Them));
        }
    };
    timeout(WAIT, work).await.unwrap();
}

#[tokio::test]
async fn a_stop_closes_what_is_open() {
    let service = Service::start(echoes()).await;
    let mut socket = service.open("/echo/one").await.unwrap();
    talk(&mut socket).await;
    service.stop.send(()).unwrap();
    let closed = timeout(WAIT, socket.receive()).await.unwrap().unwrap_err();
    assert_eq!((closed.code, closed.by), (code::GOING_AWAY, ClosedBy::Them));
    timeout(WAIT, service.task).await.unwrap().unwrap();
}

#[tokio::test]
async fn who_may_not_is_refused_before_the_change() {
    let mut router = echoes();
    router.authenticator(|token| async move {
        (token == "good").then(|| bh_model::user::User {
            id: bh_model::id::UserId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap(),
            name: "one".to_owned(),
        })
    });
    let service = Service::start(router).await;
    for (path, expected) in [("/local", 404), ("/user", 401), ("/none", 404)] {
        match service.open(path).await {
            Err(ClientError::Refused { status, .. }) => assert_eq!(status, expected, "{path}"),
            Err(other) => panic!("{path}: {other}"),
            Ok(_) => panic!("{path} was opened"),
        }
    }
    let plain = service.open("/plain").await;
    assert!(matches!(plain, Err(ClientError::BadAnswer { .. })));

    let up = "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n";
    let own = "Cookie: bh_session=good\r\nOrigin: https://vms.example\r\n";
    let other = "Cookie: bh_session=good\r\nOrigin: https://other.example\r\n";
    for (headers, status, end) in [
        (up.to_owned(), 401, "session.none"),
        (format!("{up}{other}"), 403, "http.other_origin"),
        (own.to_owned(), 426, "http.websocket_needed"),
        // Origin and user are right: only the key is missing now.
        (format!("{up}{own}"), 400, "http.bad_websocket_key"),
    ] {
        let answer = raw(&service.connector, &service.addr, "GET /user", &headers).await;
        let start = format!("HTTP/1.1 {status} ");
        assert!(answer.starts_with(&start), "{headers}: {answer}");
        assert!(answer.contains(end), "{headers}: {answer}");
    }
}

#[tokio::test]
async fn two_joined_connections_are_one_to_their_ends() {
    let behind = Service::start(echoes()).await;
    let (client, addr) = (behind.client.clone(), behind.addr.clone());
    let (told, mut ends) = tokio::sync::mpsc::unbounded_channel::<Joined>();
    let mut router = Router::new();
    router.websocket(
        "/pass",
        Access::Peer,
        "Passes on.",
        LIMITS,
        move |_, front| {
            let (client, addr, told) = (client.clone(), addr.clone(), told.clone());
            async move {
                let trust = Trust::FirstContact;
                let back = client.websocket(&addr, "/echo/one", &trust, LIMITS).await;
                told.send(join(front, back.unwrap().0).await).unwrap();
            }
        },
    );
    let front = Service::start(router).await;
    let work = async {
        let mut socket = front.open("/pass").await.unwrap();
        talk(&mut socket).await;
        socket.send(Message::Text("end".to_owned())).await.unwrap();
        let closed = socket.receive().await.unwrap_err();
        assert_eq!((closed.code, closed.by), (4001, ClosedBy::Them));
        assert_eq!(closed.reason, "as asked");
        let joined = ends.recv().await.unwrap();
        assert_eq!((joined.first, joined.closed.code), (false, 4001));

        // The other way: this side is gone without a goodbye.
        let mut socket = front.open("/pass").await.unwrap();
        talk(&mut socket).await;
        drop(socket);
        let joined = ends.recv().await.unwrap();
        assert_eq!((joined.first, joined.closed.by), (true, ClosedBy::Nobody));
    };
    timeout(WAIT, work).await.unwrap();
}
