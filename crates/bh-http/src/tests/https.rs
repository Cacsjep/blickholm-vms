//! Over TLS on the loopback address, with two identities.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bh_tls::{Acceptor, Connector, Identity, Trust, load_or_create};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::{Note, note, unique};
use crate::{Access, Client, ClientError, Method, Request, Response, Router, serve_https};

/// An identity in a folder that is removed with it.
struct Made {
    identity: Identity,
    folder: PathBuf,
}

impl Made {
    fn new() -> Self {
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
