//! Over the pipe or the socket.

use std::sync::Arc;
use std::time::Duration;

use bh_model::error::is_code;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use super::{Note, note, unique};
use crate::{
    Access, Caller, ClientError, LocalClient, LocalName, MAX_BODY, Method, Request, Response,
    Router, ServeError, serve_local,
};

struct Server {
    client: LocalClient,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Result<(), ServeError>>,
}

fn name() -> LocalName {
    if cfg!(windows) {
        LocalName::at(format!(r"\\.\pipe\{}", unique()))
    } else {
        LocalName::at(std::env::temp_dir().join(format!("{}.sock", unique())))
    }
}

async fn add_one(request: Request) -> Result<Response, Response> {
    let mut note: Note = request.json()?;
    note.number += 1;
    Ok(Response::created(&note))
}

async fn who(request: Request) -> Response {
    Response::json(&matches!(request.caller(), Caller::Local { admin: true }))
}

async fn broken(_: Request) -> Response {
    panic!("on purpose")
}

async fn slow(_: Request) -> Response {
    sleep(Duration::from_millis(300)).await;
    Response::json("done")
}

fn router() -> Router {
    let mut router = Router::new();
    router
        .route(Method::Get, "/ready", Access::Open, "Ready.", |_| async {
            Response::empty()
        })
        .route(Method::Post, "/notes", Access::Local, "Adds.", add_one)
        .route(Method::Get, "/who", Access::Local, "Who.", who)
        .route(Method::Get, "/admin", Access::LocalAdmin, "Admin.", who)
        .route(Method::Get, "/peer", Access::Peer, "Peer.", who)
        .route(Method::Get, "/broken", Access::Local, "Panics.", broken)
        .route(Method::Get, "/slow", Access::Local, "Waits.", slow);
    router
}

async fn start() -> Server {
    let name = name();
    let client = LocalClient::new(name.clone());
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let stop = async move {
            let _ = stopped.await;
        };
        serve_local(&name, Arc::new(router()), stop).await
    });
    for _ in 0..100 {
        if client.get_json::<()>("/ready").await.is_ok() {
            return Server { client, stop, task };
        }
        sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "the server did not start: {:?}",
        client.get_json::<()>("/ready").await
    );
}

fn status<T: std::fmt::Debug>(outcome: Result<T, ClientError>) -> u16 {
    match outcome {
        Err(ClientError::Refused { status, error }) => {
            assert!(error.error.ends_with('.'), "{error:?}");
            assert!(is_code(&error.code), "{error:?}");
            status
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test]
async fn a_post_goes_there_and_back() {
    let server = start().await;
    let back: Note = server.client.post_json("/notes", &note(1)).await.unwrap();
    assert_eq!(back, note(2));
}

#[tokio::test]
async fn refusals_reach_the_client() {
    let server = start().await;
    let client = &server.client;
    assert_eq!(status(client.get_json::<()>("/nothing").await), 404);
    assert_eq!(status(client.get_json::<()>("/peer").await), 404);
    assert_eq!(status(client.get_json::<()>("/notes").await), 405);
    assert_eq!(
        status(client.post_json::<_, Note>("/notes", "text").await),
        400
    );

    let large = "x".repeat(MAX_BODY);
    assert_eq!(
        status(client.post_json::<_, Note>("/notes", &large).await),
        413
    );
}

#[tokio::test]
async fn an_admin_route_answers_as_the_caller_is() {
    let server = start().await;
    let admin: bool = server.client.get_json("/who").await.unwrap();
    let answer = server.client.get_json::<bool>("/admin").await;
    if admin {
        assert!(answer.unwrap());
    } else {
        assert_eq!(status(answer), 403);
    }
}

#[tokio::test]
async fn a_panic_is_a_500_and_the_server_goes_on() {
    let server = start().await;
    assert_eq!(status(server.client.get_json::<()>("/broken").await), 500);
    server.client.get_json::<()>("/ready").await.unwrap();
}

#[tokio::test]
async fn stop_lets_a_running_request_finish_and_ends_the_server() {
    let Server { client, stop, task } = start().await;
    let running = {
        let client = client.clone();
        tokio::spawn(async move { client.get_json::<String>("/slow").await })
    };
    sleep(Duration::from_millis(100)).await;
    stop.send(()).unwrap();
    assert_eq!(running.await.unwrap().unwrap(), "done");
    timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(client.get_json::<()>("/ready").await.is_err());
}
