//! Over TLS on the loopback address, with two identities.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bh_model::id::UserId;
use bh_model::user::User;
use bh_tls::{Acceptor, Connector, Identity, Trust, load_or_create};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::{Note, note, unique};
use crate::{Access, Client, ClientError, Method, Request, Response, Router, serve_https};

/// An identity in a folder that is removed with it.
pub(super) struct Made {
    pub(super) identity: Identity,
    folder: PathBuf,
}

impl Made {
    pub(super) fn new() -> Self {
        let folder = std::env::temp_dir().join(unique());
        std::fs::create_dir_all(&folder).unwrap();
        let identity = load_or_create(&folder, &["localhost".to_owned()]).unwrap();
        Self { identity, folder }
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

async fn add_one(request: Request) -> Result<Response, Response> {
    let mut note: Note = request.json()?;
    note.number += 1;
    Ok(Response::json(&note))
}

async fn shown(request: Request) -> Response {
    Response::json(&request.caller().fingerprint())
}

fn router() -> Router {
    let mut router = Router::new();
    router
        .route(Method::Post, "/notes", Access::Open, "Adds.", add_one)
        .route(Method::Get, "/shown", Access::Peer, "Shows.", shown)
        .route(Method::Get, "/local", Access::Local, "Local.", shown);
    router
}

#[tokio::test]
async fn two_servers_talk_and_know_each_other() {
    let (server, caller) = (Made::new(), Made::new());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let (stop, stopped) = oneshot::channel::<()>();
    let acceptor = Acceptor::new(&server.identity).unwrap();
    let task = tokio::spawn(serve_https(
        listener,
        acceptor,
        Arc::new(router()),
        async move {
            let _ = stopped.await;
        },
    ));
    let client = Client::new(Connector::new(&caller.identity).unwrap());

    let (back, first): (Note, _) = client
        .post_json(&addr, "/notes", &note(1), &Trust::FirstContact)
        .await
        .unwrap();
    assert_eq!(back, note(2));
    assert_eq!(first, server.identity.fingerprint().clone());

    let pinned = Trust::Pinned(first);
    let (seen, _) = client
        .get_json::<bh_model::fingerprint::Fingerprint>(&addr, "/shown", &pinned)
        .await
        .unwrap();
    assert_eq!(seen, caller.identity.fingerprint().clone());

    let hidden = client.get_json::<()>(&addr, "/local", &pinned).await;
    assert!(
        matches!(hidden, Err(ClientError::Refused { status: 404, .. })),
        "{hidden:?}"
    );

    let other = Trust::Pinned(caller.identity.fingerprint().clone());
    let refused = client.get_json::<()>(&addr, "/shown", &other).await;
    assert!(
        matches!(refused, Err(ClientError::Tls { .. })),
        "{refused:?}"
    );

    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
}

async fn me(request: Request) -> Response {
    Response::json(&request.user().map(|user| user.name.as_str()))
}

/// Sends a request with these header lines and returns the whole answer as text.
pub(super) async fn raw(connector: &Connector, addr: &str, line: &str, headers: &str) -> String {
    let tcp = TcpStream::connect(addr).await.unwrap();
    let (mut stream, _) = connector.connect(tcp, &Trust::FirstContact).await.unwrap();
    let request =
        format!("{line} HTTP/1.1\r\nHost: vms.example\r\nConnection: close\r\n{headers}\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
    let mut answer = Vec::new();
    let end = stream.read_to_end(&mut answer);
    timeout(Duration::from_secs(5), end).await.unwrap().unwrap();
    String::from_utf8(answer).unwrap()
}

#[tokio::test]
async fn a_user_route_needs_the_cookie_of_a_session() {
    let (server, caller) = (Made::new(), Made::new());
    let web = server.folder.join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), "<p>").unwrap();
    let mut router = Router::new();
    router
        .route(Method::Get, "/me", Access::User, "Me.", me)
        .route(Method::Post, "/me", Access::User, "Me.", me)
        .route(Method::Get, "/open", Access::Open, "Open.", me)
        .route(Method::Post, "/open", Access::Open, "Open.", me)
        .files("/", web)
        .authenticator(|token| async move {
            (token == "good").then(|| User {
                id: UserId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap(),
                name: "one".to_owned(),
            })
        });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let (stop, stopped) = oneshot::channel::<()>();
    let acceptor = Acceptor::new(&server.identity).unwrap();
    let task = tokio::spawn(serve_https(
        listener,
        acceptor,
        Arc::new(router),
        async move {
            let _ = stopped.await;
        },
    ));
    let connector = Connector::new(&caller.identity).unwrap();

    let good = "Cookie: bh_session=good\r\n";
    let own = "Cookie: bh_session=good\r\nOrigin: https://vms.example\r\n";
    let other = "Cookie: bh_session=good\r\nOrigin: https://other.example\r\n";
    for (line, headers, status, end) in [
        ("GET /me", "", "401", r#""error":"Nobody is signed in"#),
        (
            "GET /me",
            "Cookie: bh_session=bad\r\n",
            "401",
            "session.none",
        ),
        ("GET /me", good, "200", "\"one\""),
        ("GET /me", other, "200", "\"one\""),
        ("POST /me", own, "200", "\"one\""),
        ("POST /me", other, "403", "http.other_origin"),
        ("GET /open", "", "200", "null"),
        ("POST /open", other, "403", "http.other_origin"),
        ("POST /open", own, "200", "\"one\""),
        ("POST /open", "", "200", "null"),
        ("GET /open", good, "200", "\"one\""),
        ("GET /", "", "200", "<p>"),
        ("HEAD /index.html", "", "200", "content-length: 3"),
        ("GET /missing.js", "", "404", "http.not_found"),
    ] {
        let answer = raw(&connector, &addr, line, headers).await;
        let start = format!("HTTP/1.1 {status} ");
        assert!(answer.starts_with(&start), "{line} {headers}: {answer}");
        assert!(answer.contains(end), "{line} {headers}: {answer}");
        assert_eq!(answer.contains("<p>"), line == "GET /", "{answer}");
    }

    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
}
