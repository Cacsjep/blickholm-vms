//! Cameras from the page to the recording server and back, with recording servers that are played
//! by the tests.

use bh_http::ws::{Limits as SocketLimits, WebSocket};
use bh_http::{Access, Method, Request, Response};
use bh_management::session::Limits;
use bh_model::server::Server;
use bh_node::Service;
use bh_node::testing::Running as Recorder;
use bh_tls::Trust;
use serde_json::{Value, json};

use super::testing::{Browser, Folder, refused};
use super::{Peer, connect, decided, page, request, result, show, with_database};

const FIRST: &str = "Camera-one-7319";
const SECOND: &str = "Camera-two-4182";

impl Peer {
    async fn config(&self, after: &Value) -> Value {
        let path = format!("/api/server/config?after={after}");
        let client = self.node.client();
        let trust = Trust::FirstContact;
        let answer = client.get_json::<Value>(&self.address, &path, &trust).await;
        answer.unwrap().0
    }

    async fn report(&self, said: Value) {
        let (client, path) = (self.node.client(), "/api/server/report");
        let trust = Trust::FirstContact;
        let answer = client.post_json::<_, ()>(&self.address, path, &said, &trust);
        answer.await.unwrap();
    }
}

async fn joined(browser: &mut Browser, peer: &Peer, name: &str) -> Server {
    let asked = peer.ask(&request(name, "0.1.0")).await;
    decided(browser, &asked, "server.accept").await
}

/// Does it to one thing and gives back the result, which has to be a success.
pub(super) async fn done(browser: &mut Browser, name: &str, id: &Value, with: Value) -> Value {
    let body = json!({ "targets": { "ids": [id] }, "with": with });
    let answer = result(browser, name, body).await;
    assert_eq!(answer["state"], "done", "{name}: {answer}");
    answer
}

pub(super) async fn failed(browser: &mut Browser, name: &str, id: &Value, with: Value) -> String {
    let body = json!({ "targets": { "ids": [id] }, "with": with });
    let answer = result(browser, name, body).await;
    assert_eq!(answer["state"], "failed", "{name}: {answer}");
    answer["error"]["code"].as_str().unwrap().to_owned()
}

pub(super) async fn camera(browser: &mut Browser, server: &Server, password: &str) -> Value {
    let with = json!({
        "driver": "onvif", "address": "192.0.2.20", "login": "viewer", "password": password
    });
    let added = done(browser, "device.add", &json!(server.id), with).await;
    assert!(!added.to_string().contains(password));
    added["thing"]["id"].clone()
}

/// What a driver finds at a camera with two streams.
fn found(device: &Value) -> Value {
    let stream = |key: &str, width: u16, height: u16| {
        json!({
            "key": key, "name": key, "profile": "ours",
            "offer": { "codec": "h264", "size": { "width": width, "height": height } }
        })
    };
    json!({
        "device": device,
        "facts": { "model": "Model 1" },
        "sensors": [{
            "number": 1, "key": "source_1",
            "streams": [stream("large", 1920, 1080), stream("small", 640, 360)]
        }]
    })
}

fn kinds(config: &Value) -> Vec<&str> {
    let put = config["change"]["put"].as_array().unwrap();
    put.iter()
        .map(|one| one["kind"].as_str().unwrap())
        .collect()
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_recording_server_gets_its_own_part_and_no_other_password() {
    with_database(|settings| async move {
        let running = page::start(settings.clone(), Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let (one, two) = (Peer::new(&running), Peer::new(&running));
        let asked = one.ask(&request("rec-01.vms.example", "0.1.0")).await;
        let path = "/api/server/config";
        assert_eq!(
            refused(one.get(path).await).0,
            403,
            "nobody accepted it yet"
        );
        let first = decided(&mut browser, &asked, "server.accept").await;
        let second = joined(&mut browser, &two, "rec-02.vms.example").await;
        let mine = camera(&mut browser, &first, FIRST).await;
        let other = camera(&mut browser, &second, SECOND).await;

        let config = one.config(&json!(0)).await;
        assert_eq!(config["change"]["full"], true);
        assert_eq!(kinds(&config), ["device", "rule"]);
        let expected = json!([{ "device": mine, "password": FIRST }]);
        assert_eq!(config["passwords"], expected);
        assert!(!config["change"].to_string().contains(FIRST));
        let text = config.to_string();
        assert!(!text.contains(SECOND) && !text.contains(other.as_str().unwrap()));
        assert!(two.config(&json!(0)).await.to_string().contains(SECOND));

        // What the other one says about it counts for nothing.
        let applied = json!([{
            "kind": "device", "id": mine, "revision": 1, "state": "applied"
        }]);
        two.report(json!({ "applied": applied, "seen": [found(&mine)] }))
            .await;
        let cameras = done(&mut browser, "device.children", &mine, json!({})).await;
        assert_eq!(cameras["things"], json!([]));
        let rows = done(&mut browser, "server.children", &json!(first.id), json!({})).await;
        assert_eq!(rows["things"][0]["state"]["state"], "waiting");

        // A request that waits is answered by the change it waits for.
        let revision = one.config(&json!(0)).await["change"]["revision"].clone();
        let id = json!(first.id);
        let with = json!({ "driver": "rtsp", "address": "192.0.2.21", "path": "live" });
        let (config, _) = tokio::join!(
            one.config(&revision),
            done(&mut browser, "device.add", &id, with)
        );
        assert_eq!(kinds(&config), ["device"]);
        let value = &config["change"]["put"][0]["value"];
        assert_eq!(value["settings"]["path"], "/live");
        assert_eq!(config["passwords"], json!([]));

        let entries = connect(&settings).await.audit(None).await.unwrap();
        let entries = format!("{entries:?}");
        assert!(entries.contains("device.add"));
        assert!(!entries.contains(FIRST) && !entries.contains(SECOND));
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_camera_is_found_set_and_removed() {
    with_database(|settings| async move {
        let running = page::start(settings.clone(), Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let server = joined(&mut browser, &peer, "rec-01.vms.example").await;
        let device = camera(&mut browser, &server, FIRST).await;
        peer.report(json!({
            "storages": [{ "name": "Disk", "path": "/var/lib/video" }],
            "seen": [found(&device)]
        }))
        .await;
        // Said twice, it is still one camera. The notices are those of the last report.
        let notices = json!([{ "code": "a.b", "values": { "x": "1" }, "error": "No." }]);
        let id = json!(server.id);
        for expected in [notices, json!([])] {
            let mut seen = found(&device);
            seen["notices"] = expected.clone();
            peer.report(json!({ "seen": [seen] })).await;
            let rows = done(&mut browser, "server.children", &id, json!({})).await;
            assert_eq!(rows["things"][0]["notices"], expected);
            let rows = done(&mut browser, "device.children", &device, json!({})).await;
            let sensor = &rows["things"][0]["id"];
            let shown = done(&mut browser, "sensor.show", sensor, json!({})).await;
            assert_eq!(shown["value"]["notices"], expected);
        }

        let rows = done(&mut browser, "device.children", &device, json!({})).await;
        assert_eq!(rows["things"].as_array().unwrap().len(), 1);
        let sensor = rows["things"][0]["id"].clone();
        let system = show(&mut browser).await;
        let expected = json!([{ "id": sensor, "name": "192.0.2.20", "server": server.id }]);
        assert_eq!(
            (json!(system.cameras), system.cameras_more),
            (expected, false)
        );
        for (is_on, count) in [(false, 0), (true, 1)] {
            let with = json!({ "is_on": is_on });
            done(&mut browser, "device.set", &device, with).await;
            assert_eq!(show(&mut browser).await.cameras.len(), count);
        }
        let shown = done(&mut browser, "sensor.show", &sensor, json!({})).await;
        let shown = &shown["value"];
        assert_eq!(shown["sensor"]["name"], "192.0.2.20");
        assert_eq!(shown["device"]["seen"]["model"], "Model 1");
        assert_eq!(shown["sensitivity"], 50);
        assert_eq!(shown["threshold"], 50);
        let [large, small] = shown["streams"].as_array().unwrap().as_slice() else {
            panic!("two streams");
        };
        assert_eq!(large["uses"], json!(["live"]));
        assert_eq!(small["uses"], json!(["live_small", "analysis"]));
        let does = &shown["does"][0];
        assert_eq!(does["rule"]["while"], "motion");
        assert_eq!(does["stream"], large["stream"]["id"]);
        assert_eq!(does["storage_name"], "Disk");
        assert_eq!(does["days"], 30);

        let stream = large["stream"]["id"].clone();
        let applied = json!([
            { "kind": "device", "id": device, "revision": 1, "state": "applied" },
            { "kind": "sensor", "id": sensor, "revision": 1, "state": "applied" },
            { "kind": "stream", "id": small["stream"]["id"], "revision": 1, "state": "applied" },
            { "kind": "stream", "id": stream, "revision": 1, "state": "failed",
              "error": { "code": "stream.refused", "error": "The camera refused it." } }
        ]);
        peer.report(json!({ "applied": applied })).await;
        let rows = done(
            &mut browser,
            "server.children",
            &json!(server.id),
            json!({}),
        )
        .await;
        let state = &rows["things"][0]["state"];
        assert_eq!(state["state"], "failed");
        assert_eq!(state["error"]["code"], "stream.refused");

        let with = json!({ "codec": "h265", "transport": "tcp", "always_runs": true });
        let set = done(&mut browser, "stream.set", &stream, with).await;
        assert_eq!(set["thing"]["wish"]["codec"], "h265");
        let with = json!({ "sensitivity": 80 });
        done(&mut browser, "motion.set", &sensor, with).await;
        let with = json!({ "threshold": 30 });
        done(&mut browser, "motion.set", &sensor, with).await;
        let code = failed(&mut browser, "motion.set", &sensor, json!({})).await;
        assert_eq!(code, "motion.nothing_given");
        let shown = done(&mut browser, "sensor.show", &sensor, json!({})).await;
        let shown = &shown["value"];
        assert_eq!(shown["sensitivity"], 80);
        assert_eq!(shown["threshold"], 30);
        let config = peer.config(&json!(0)).await.to_string();
        let transport = json!({ stream.as_str().unwrap(): "tcp" }).to_string();
        let sensitivity = json!({ sensor.as_str().unwrap(): 80 }).to_string();
        let threshold = json!({ sensor.as_str().unwrap(): 30 }).to_string();
        assert!(config.contains(&transport) && config.contains(&sensitivity));
        assert!(config.contains(&threshold));

        // The stored password never goes to another address.
        let with = json!({ "address": "192.0.2.99" });
        let code = failed(&mut browser, "device.set", &device, with).await;
        assert_eq!(code, "device.password_needed");
        let with = json!({ "address": "192.0.2.99", "password": SECOND });
        let set = done(&mut browser, "device.set", &device, with).await;
        assert!(!set.to_string().contains(SECOND));
        let config = peer.config(&json!(0)).await;
        assert_eq!(config["passwords"][0]["password"], SECOND);

        let revision = config["change"]["revision"].clone();
        done(&mut browser, "device.remove", &device, json!({})).await;
        let gone = peer.config(&revision).await["change"]["gone"].to_string();
        assert!(gone.contains(device.as_str().unwrap()));
        let entries = connect(&settings).await.audit(None).await.unwrap();
        let entries = format!("{entries:?}");
        assert!(!entries.contains(FIRST) && !entries.contains(SECOND));
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn another_certificate_is_remembered_only_when_a_person_says_so() {
    with_database(|settings| async move {
        let running = page::start(settings.clone(), Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let server = joined(&mut browser, &peer, "rec-01.vms.example").await;
        let device = camera(&mut browser, &server, FIRST).await;
        let (old, new) = ("ab".repeat(32), "cd".repeat(32));
        let shown = |certificate: &str| {
            let way = json!({ "encrypted": true, "method": "digest" });
            let facts = json!({ "certificate": certificate, "way": way });
            json!({ "seen": [{ "device": device, "facts": facts }] })
        };
        let seen = |config: &Value| config["change"]["put"][0]["value"]["seen"].clone();

        peer.report(shown(&old)).await;
        peer.report(shown(&new)).await;
        let config = peer.config(&json!(0)).await;
        assert_eq!(seen(&config)["certificate"], old);
        assert_eq!(seen(&config)["way"]["encrypted"], true);

        let revision = config["change"]["revision"].clone();
        let answer = done(&mut browser, "device.trust", &device, json!({})).await;
        assert_eq!(answer["thing"]["id"], device);
        assert_eq!(answer["thing"]["seen"]["certificate"], Value::Null);
        let config = peer.config(&revision).await;
        assert_eq!(kinds(&config), ["device"]);
        assert_eq!(seen(&config)["certificate"], Value::Null);
        assert_eq!(seen(&config)["way"], Value::Null);
        assert_eq!(config["passwords"][0]["password"], FIRST);
        let entries = connect(&settings).await.audit(None).await.unwrap();
        assert_eq!(entries[0].entry.action, "device.trust");
        assert_eq!(json!(entries[0].entry.before)["seen"]["certificate"], old);

        peer.report(shown(&new)).await;
        let config = peer.config(&json!(0)).await;
        assert_eq!(seen(&config)["certificate"], new);

        // Each time it is another number, and nothing else of the device changes.
        let mut value = config["change"]["put"][0]["value"].clone();
        let mut revision = config["change"]["revision"].clone();
        for count in [1, 2] {
            done(&mut browser, "device.retry", &device, json!({})).await;
            let config = peer.config(&revision).await;
            revision = config["change"]["revision"].clone();
            value["settings"]["retry"] = json!(count);
            assert_eq!(config["change"]["put"][0]["value"], value);
        }
        let entries = connect(&settings).await.audit(None).await.unwrap();
        assert_eq!(entries[0].entry.action, "device.retry");
        assert_eq!(json!(entries[0].entry.after)["retry"], 2);
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn sound_and_metadata_are_streams_without_wishes() {
    with_database(|settings| async move {
        let running = page::start(settings, Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let server = joined(&mut browser, &peer, "rec-01.vms.example").await;
        let device = camera(&mut browser, &server, FIRST).await;
        // Known as video from a recording server that did not say the kind yet.
        let mut seen = found(&device);
        let old = json!({ "key": "events", "name": "events", "profile": "ours" });
        seen["sensors"][0]["streams"] = json!([old]);
        peer.report(json!({ "seen": [seen] })).await;
        let sound = json!({ "codec": "g711u", "sample_rate": 8000, "channels": 1 });
        let stream = |key: &str, kind: &str, offer: &Value| {
            json!({ "key": key, "name": key, "profile": "ours", "kind": kind, "offer": offer })
        };
        let metadata = json!({ "codec": "onvif_metadata" });
        seen["sensors"][0]["streams"] = json!([
            stream("events", "metadata", &metadata),
            stream("microphone", "sound", &sound)
        ]);
        peer.report(json!({ "seen": [seen] })).await;

        let rows = done(&mut browser, "device.children", &device, json!({})).await;
        let sensor = rows["things"][0]["id"].clone();
        let shown = done(&mut browser, "sensor.show", &sensor, json!({})).await;
        let [first, second] = shown["value"]["streams"].as_array().unwrap().as_slice() else {
            panic!("two streams");
        };
        assert_eq!(first["stream"]["kind"], "metadata");
        assert_eq!(first["stream"]["offer"]["codec"], "onvif_metadata");
        assert_eq!(second["stream"]["kind"], "sound");
        assert_eq!(second["stream"]["offer"]["sample_rate"], 8000);
        assert_eq!(second["uses"], json!([]));

        let id = second["stream"]["id"].clone();
        let code = failed(&mut browser, "stream.set", &id, json!({ "rate": 5 })).await;
        assert_eq!(code, "stream.wish_not_video");
        let with = json!({ "transport": "tcp", "always_runs": true });
        let set = done(&mut browser, "stream.set", &id, with).await;
        assert_eq!(set["thing"]["always_runs"], true);
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn rules_and_storages_are_changed() {
    with_database(|settings| async move {
        let running = page::start(settings, Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let server = joined(&mut browser, &peer, "rec-01.vms.example").await;
        let disk = json!({ "storages": [{ "name": "Disk", "path": "/var/lib/video" }] });
        peer.report(disk).await;
        let with = json!({ "days": 7 });
        let listed = done(&mut browser, "storage.list", &json!(server.id), json!({})).await;
        let storage = listed["things"][0]["id"].clone();
        assert_eq!(listed["things"][0]["is_default"], true);
        let set = done(&mut browser, "storage.set", &storage, with).await;
        assert_eq!(set["thing"]["keep"]["days"], 7);
        let with = json!({ "is_default": false });
        let code = failed(&mut browser, "storage.set", &storage, with).await;
        assert_eq!(code, "storage.default_needed");

        let body = json!({ "with": { "name": "Always", "while": "always", "days": 3 } });
        let added = result(&mut browser, "rule.add", body).await;
        assert_eq!(added["thing"]["cameras"]["which"], "any", "{added}");
        let rule = added["thing"]["id"].clone();
        let with = json!({ "is_on": false });
        let set = done(&mut browser, "rule.set", &rule, with).await;
        assert_eq!(set["thing"]["is_on"], false);
        assert_eq!(set["thing"]["record"]["days"], 3);
        let listed = result(&mut browser, "rule.list", json!({})).await;
        assert_eq!(listed["things"].as_array().unwrap().len(), 2);
        done(&mut browser, "rule.remove", &rule, json!({})).await;
        let listed = result(&mut browser, "rule.list", json!({})).await;
        assert_eq!(listed["things"].as_array().unwrap().len(), 1);
        running.end().await;
    })
    .await;
}

/// Says back what it is told first, and which camera it is asked about.
fn recorder() -> Service {
    let mut service = Service::new();
    let echo = |_: Request, mut socket: WebSocket| async move {
        if let Ok(hello) = socket.receive().await {
            let _ = socket.send(hello).await;
        }
        socket.close(4001, "enough").await;
    };
    let limits = SocketLimits::default();
    let state = |request: Request| async move {
        Response::json(&json!({ "sensor": request.query("sensor") }))
    };
    service
        .routes()
        .websocket("/api/media/session", Access::Peer, "Echo.", limits, echo)
        .route(
            Method::Get,
            "/api/media/state",
            Access::Peer,
            "State.",
            state,
        );
    service
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn video_passes_through_for_those_who_may_see_it() {
    with_database(|settings| async move {
        let running = page::start(settings, Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let served = Recorder::start(|_| recorder()).await;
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
        let asked = peer.ask(&serde_json::from_value(body).unwrap()).await;
        let path = format!("/api/media/session?server={}", asked.id.as_str());
        let answer = browser.watch(&path).await;
        assert!(answer.contains("media.not_accepted"), "{answer}");

        let server = decided(&mut browser, &asked, "server.accept").await;
        let answer = browser.watch(&path).await;
        assert!(answer.contains(r#""do":"hello""#), "{answer}");
        assert!(answer.contains(r#""name":"admin""#) && answer.contains("enough"));
        let answer = browser.watch("/api/media/session?server=x").await;
        assert!(answer.contains("media.not_visible"), "{answer}");
        browser.cookie = browser.cookie.map(|_| "of-nobody".to_owned());
        let answer = browser.watch(&path).await;
        assert!(answer.contains("session.none"), "{answer}");

        let mut browser = page::sign_in_again(&running).await;
        let device = camera(&mut browser, &server, FIRST).await;
        peer.report(json!({ "seen": [found(&device)] })).await;
        let rows = done(&mut browser, "device.children", &device, json!({})).await;
        let sensor = rows["things"][0]["id"].clone();
        let state = done(&mut browser, "stream.state", &sensor, json!({})).await;
        assert_eq!(state["value"], json!({ "sensor": sensor }));
        served.node.stop().request();
        served.end().await.unwrap();
        running.end().await;
    })
    .await;
}
