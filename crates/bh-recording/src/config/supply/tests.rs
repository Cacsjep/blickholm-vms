use std::sync::{Arc, Mutex};

use bh_http::{Access, Method, Request, Response};
use bh_node::Service;
use bh_node::testing::{Running, soon};
use bh_pipeline::Pipeline;
use serde_json::{Value, json};

use super::*;
use crate::config::reports;
use crate::testing::{DEVICE, PASSWORD, Rig, SENSOR, fake};

/// A management server that has one configuration, and takes reports.
async fn management(answer: Value, reports: Arc<Mutex<Vec<Value>>>) -> Running {
    Running::start(move |_| {
        let mut service = Service::new();
        service
            .routes()
            .route(
                Method::Get,
                "/api/server/config",
                Access::Peer,
                "Gives the configuration.",
                move |request: Request| {
                    let answer = answer.clone();
                    async move {
                        if request.query("after") != Some("0") {
                            sleep(Duration::from_secs(10)).await;
                        }
                        Response::json(&answer)
                    }
                },
            )
            .route(
                Method::Post,
                "/api/server/report",
                Access::Peer,
                "Takes a report.",
                move |request: Request| {
                    let report = request.json::<Value>();
                    let reports = reports.clone();
                    async move {
                        reports.lock().unwrap().push(report?);
                        Ok::<_, Response>(Response::empty())
                    }
                },
            );
        service
    })
    .await
}

#[tokio::test]
async fn it_is_asked_for_applied_reported_and_kept() {
    let rig = Rig::new();
    let answer = json!({
        "change": {"revision": 7, "full": true, "put": rig.puts(), "gone": []},
        "passwords": [{"device": DEVICE, "password": PASSWORD}],
    });
    let received = Arc::new(Mutex::new(Vec::new()));
    let server = management(answer, received.clone()).await;
    let target = Target {
        address: server.address.clone(),
        fingerprint: server.node.fingerprint(),
    };
    let ours = Belonging::fixed(Some(target.clone()), true);
    let supply = tokio::spawn(Supply::new(&rig.node, &ours, &rig.cameras).run());
    let pause = reports::Pause {
        gather: Duration::from_millis(10),
        failed: Duration::from_millis(10),
    };
    let outbox = rig.cameras.outbox().clone();
    let sending = tokio::spawn(reports::send(rig.node.clone(), ours, outbox, pause));

    let is_applied = || {
        let received = received.lock().unwrap();
        let all = received
            .iter()
            .filter_map(|report| report["applied"].as_array());
        all.flatten()
            .any(|one| one["id"] == SENSOR && one["state"] == "applied" && one["revision"] == 7)
    };
    let kept = rig.folder.0.join("configuration.json");
    soon(async {
        while !is_applied() || !kept.exists() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    supply.abort();
    sending.abort();

    // After a start without the management server the last one counts.
    let cameras = Cameras::new(&rig.node, Arc::new(fake), Pipeline::new());
    let away = Belonging::fixed(Some(target), false);
    let supply = tokio::spawn(Supply::new(&rig.node, &away, &cameras).run());
    soon(async {
        while cameras.revision() != 7 {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(cameras.world().passwords[DEVICE].reveal(), PASSWORD);
    rig.node.stop().request();
    soon(supply).await.unwrap();
    rig.cameras.end().await;
}
