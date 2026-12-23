//! The search for devices, with a recording server that is played by the test.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bh_http::{Access, Method, Request, Response};
use bh_management::session::Limits;
use bh_node::Service;
use bh_node::testing::Running as Recorder;
use serde_json::{Value, json};

use super::devices::{camera, done, failed};
use super::testing::Folder;
use super::{Peer, connect, decided, page, result, with_database};

/// Counts how often it is asked, and always finds the same.
fn recorder(asked: Arc<AtomicU32>) -> Service {
    let search = move |request: Request| {
        asked.fetch_add(1, Ordering::SeqCst);
        async move {
            let body: Value = request.json()?;
            assert_eq!(body, json!({ "seconds": 2 }));
            let one = |address: &str| {
                json!({
                    "driver": "onvif", "address": address, "port": null, "services": [],
                    "name": "Found-one", "model": null, "serial": null, "mac": null,
                    "about": null, "how": "ws_discovery"
                })
            };
            let error = json!({ "code": "a.b", "error": "No." });
            let found = [one("192.0.2.20"), one("198.51.100.7")];
            Ok::<_, Response>(Response::json(
                &json!({ "found": found, "errors": [error] }),
            ))
        }
    };
    let mut service = Service::new();
    service.routes().route(
        Method::Post,
        "/api/devices/search",
        Access::Peer,
        "Search.",
        search,
    );
    service
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn devices_are_searched_where_the_recording_server_is() {
    with_database(|settings| async move {
        let running = page::start(settings.clone(), Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let asked = Arc::new(AtomicU32::new(0));
        let served = Recorder::start(|_| recorder(Arc::clone(&asked))).await;
        let peer = Peer {
            node: served.node.clone(),
            address: running.address.clone(),
            _folder: Folder::new(),
        };
        let port = served.address.rsplit(':').next().unwrap();
        let body = json!({
            "name": "rec-01.vms.example", "role": "active", "version": "0.1.0",
            "address": format!("192.0.2.7:{port}")
        });
        let waiting = peer.ask(&serde_json::from_value(body).unwrap()).await;
        let id = json!(waiting.id);
        let code = failed(&mut browser, "device.search", &id, json!({})).await;
        assert_eq!(code, "device.search_not_accepted");
        let server = decided(&mut browser, &waiting, "server.accept").await;
        let device = camera(&mut browser, &server, "Only-for-this-test").await;

        let trial = json!({ "targets": { "ids": [id] }, "try": true });
        let tried = result(&mut browser, "device.search", trial.clone()).await;
        assert_eq!(tried, json!({ "target": id, "state": "done" }));
        assert_eq!(asked.load(Ordering::SeqCst), 0, "a trial does not search");

        let with = json!({ "seconds": 2 });
        let answer = done(&mut browser, "device.search", &id, with).await;
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        let [first, second] = answer["value"]["found"].as_array().unwrap().as_slice() else {
            panic!("two devices");
        };
        assert_eq!((&first["known"], &second["known"]), (&device, &Value::Null));
        assert_eq!(second["address"], "198.51.100.7");
        assert_eq!(second["how"], "ws_discovery");
        assert_eq!(answer["value"]["errors"][0]["code"], "a.b");

        let entries = connect(&settings).await.audit(None).await.unwrap();
        let newest = &entries[0].entry;
        assert_eq!(
            (newest.action.as_str(), newest.trial),
            ("device.search", false)
        );
        assert_eq!(newest.target.as_ref().unwrap().id, server.id.as_str());
        assert_eq!(json!(newest.after), json!({ "found": 2 }));
        assert!(!format!("{entries:?}").contains("Found-one"));

        served.node.stop().request();
        served.end().await.unwrap();
        let tried = result(&mut browser, "device.search", trial).await;
        assert_eq!(tried["state"], "failed", "it is not connected any more");
        running.end().await;
    })
    .await;
}
