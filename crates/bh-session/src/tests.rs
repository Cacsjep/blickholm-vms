use bh_http::ClientError;
use bh_http::ws::{Message, WebSocket};
use bh_media::{Flags, FrameHeader};
use bh_model::service::ServiceKind;
use bh_node::testing::{self, Folder, Running, soon};
use bh_node::{Node, Service};
use bh_tls::Trust;
use serde_json::{Value, json};

use super::*;
use crate::testing::{Fake, Owner, SENSOR, START};

mod moves;
mod parts;

const HELLO: &str = r#"{"do":"hello","user":{"id":"1","name":"Kim"}}"#;

/// A recording server that belongs to the management server that asks.
struct Bench {
    server: Running,
    asks: Node,
    cameras: Arc<Fake>,
    _folders: [Folder; 2],
}

impl Bench {
    /// `is_on`: the camera plays; else it was recorded.
    async fn new(is_on: bool) -> Self {
        let video = Folder::new();
        let cameras = Arc::new(Fake::new(is_on, &video));
        let (asks, folder) = testing::node(ServiceKind::Management);
        let for_server = cameras.clone();
        let owner = Arc::new(Owner(asks.fingerprint()));
        let server = Running::start(move |node| {
            let mut service = Service::new();
            add(service.routes(), node.stop(), owner, for_server);
            service
        })
        .await;
        Self {
            server,
            asks,
            cameras,
            _folders: [video, folder],
        }
    }

    async fn connect(&self, asks: &Node) -> Line {
        let trust = Trust::Pinned(self.server.node.fingerprint());
        let path = "/api/media/session";
        let client = asks.client();
        let opening = client.websocket(&self.server.address, path, &trust, Limits::default());
        Line(opening.await.unwrap().0)
    }

    async fn get(&self, path: &str) -> Result<Value, ClientError> {
        let trust = Trust::Pinned(self.server.node.fingerprint());
        let client = self.asks.client();
        let asking = client.get_json(&self.server.address, path, &trust);
        asking.await.map(|(answer, _)| answer)
    }
}

struct Line(WebSocket);

impl Line {
    async fn say(&self, message: Value) {
        self.0
            .send(Message::Text(message.to_string()))
            .await
            .unwrap();
    }

    /// The next answer about the video, or the next frame.
    async fn next(&mut self) -> Result<Value, FrameHeader> {
        loop {
            match soon(self.0.receive()).await.unwrap() {
                Message::Text(text) => {
                    let answer: Value = serde_json::from_str(&text).unwrap();
                    if answer["say"] != "state" && answer["say"] != "parts" {
                        return Ok(answer);
                    }
                }
                Message::Binary(bytes) => {
                    let (header, data) = FrameHeader::split(&bytes).unwrap();
                    assert_eq!(data, [0, 0, 0, 2, 0x65, 1]);
                    return Err(header);
                }
            }
        }
    }

    async fn said(&mut self) -> Value {
        self.next().await.expect("a frame came")
    }

    /// The numbers and flags of the frames up to the next answer, which comes with them.
    async fn frames(&mut self, most: usize) -> Vec<(i64, Flags)> {
        let mut all = Vec::new();
        while all.len() < most {
            let header = self.next().await.expect_err("an answer came");
            all.push(((header.time.get() - START) / 40_000, header.flags));
        }
        all
    }

    async fn open(&self) {
        self.say(serde_json::from_str(HELLO).unwrap()).await;
        let open =
            json!({"do": "open", "track": 3, "sensor": SENSOR, "stream": "auto", "width": 1920});
        self.say(open).await;
    }
}

fn at(number: i64) -> String {
    stamp::iso((START + number * 40_000) / 1_000).unwrap()
}

#[tokio::test]
async fn live_video_comes_with_its_set_up_and_its_state() {
    let bench = Bench::new(true).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    line.say(json!({"do": "live", "req": 7, "tracks": [3]}))
        .await;
    let config = line.said().await;
    assert_eq!(
        (&config["say"], &config["track"]),
        (&json!("config"), &json!(3))
    );
    assert_eq!(config["codec"], "avc1.42001e");
    assert_eq!(config["kind"], "video");
    let first = line.next().await.unwrap_err();
    assert!(first.flags.start_point);
    assert_eq!((first.track, first.request), (3, 7));
    assert_eq!(json!(first.config), config["config"]);
    let second = line.next().await.unwrap_err();
    assert_eq!(second.sequence, first.sequence + 1);

    let state = soon(async {
        loop {
            if let Message::Text(text) = line.0.receive().await.unwrap() {
                let state: Value = serde_json::from_str(&text).unwrap();
                if state["phase"] == "running" {
                    return state;
                }
            }
        }
    });
    let state = state.await;
    assert_eq!(
        (&state["say"], &state["track"]),
        (&json!("state"), &json!(3))
    );
    let motion = json!({
        "on": true, "value": 60, "threshold": 50, "detected_by": "frame_sizes",
        "detected_why": {"code": "a.c", "error": "No."},
    });
    assert_eq!(state["motion"], motion);
    assert_eq!(state["recording"], false);
    let whole = bench
        .get(&format!("/api/media/state?sensor={SENSOR}"))
        .await
        .unwrap();
    assert_eq!(whole["motion"], motion);
    let streams = whole["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 3);
    assert_eq!(
        (&streams[0]["kind"], &streams[0]["given_up"]),
        (&json!("video"), &Value::Null)
    );
    let metadata = &streams[2];
    assert_eq!(
        (&metadata["kind"], &metadata["phase"]),
        (&json!("metadata"), &json!("waiting"))
    );
    assert_eq!(
        (&metadata["frames"], &metadata["dropped"]),
        (&json!(1), &json!(3))
    );
    assert_eq!(metadata["given_up"]["code"], "a.b");
    assert_eq!(metadata["empty"], 5);
    assert_eq!(whole["storages"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn recordings_are_found_and_played_in_both_directions() {
    let bench = Bench::new(false).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    line.say(json!({"do": "goto", "req": 1, "tracks": [3], "at": at(30), "frames": "all"}))
        .await;
    let position = line.said().await;
    // From the start point to 8 pictures behind the wanted one.
    assert_eq!(
        (&position["say"], &position["frames"]),
        (&json!("position"), &json!(14))
    );
    assert_eq!(
        (&position["from"], &position["gap"]),
        (&json!(at(25)), &Value::Null)
    );
    assert_eq!(line.said().await["say"], "config");
    let frames = line.frames(14).await;
    assert!(frames[0].0 == 25 && frames[0].1.start_point);
    let hidden: Vec<_> = frames
        .iter()
        .filter(|(_, flags)| flags.decode_only)
        .collect();
    assert_eq!(hidden.len(), 5);
    let last: Vec<_> = frames
        .iter()
        .filter(|(_, flags)| flags.last_of_answer)
        .collect();
    assert_eq!(last, [&frames[13]]);

    line.say(json!({"do": "goto", "req": 2, "tracks": [3], "at": at(30), "frames": "key"}))
        .await;
    assert_eq!(line.said().await["frames"], 1);
    assert!(line.frames(1).await[0].1.last_of_answer);

    // Nothing is sent before the page takes something.
    let play = |req: u32, from: i64, way: &str, frames: &str| json!({"do": "play", "req": req, "tracks": [3], "from": at(from), "direction": way, "frames": frames});
    line.say(play(3, 80, "forward", "all")).await;
    let more = json!({"do": "more", "track": 3, "bytes": 1_000_000});
    line.say(more.clone()).await;
    let numbers =
        |frames: Vec<(i64, Flags)>| frames.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert_eq!(
        numbers(line.frames(25).await),
        (75..100).collect::<Vec<_>>()
    );
    assert_eq!(
        line.said().await,
        json!({"say": "end", "track": 3, "req": 3})
    );

    line.say(play(4, 30, "backward", "all")).await;
    line.say(more.clone()).await;
    let expected: Vec<i64> = (25..50).chain(0..25).collect();
    assert_eq!(numbers(line.frames(50).await), expected);
    assert_eq!(line.said().await["say"], "end");

    line.say(play(5, 99, "backward", "key")).await;
    line.say(more).await;
    assert_eq!(numbers(line.frames(4).await), [75, 50, 25, 0]);
    assert_eq!(line.said().await["say"], "end");

    line.say(json!({"do": "goto", "req": 6, "tracks": [3], "at": at(500)}))
        .await;
    let position = line.said().await;
    assert_eq!(
        (&position["frames"], &position["before"]),
        (&json!(0), &json!(at(100)))
    );
    assert_eq!(position["gap"]["reason"], "disabled");

    let (from, to) = ((START - 1_000_000) / 1_000, (START + 10_000_000) / 1_000);
    let path = format!("/api/media/timeline?sensor={SENSOR}&from={from}&to={to}");
    let row = bench.get(&path).await.unwrap();
    let recorded = &row["spans"][0];
    assert_eq!(recorded["kind"], "recorded");
    assert_eq!(
        (&recorded["from"], &recorded["to"]),
        (&json!(from + 1_000), &json!(from + 5_000))
    );
    assert_eq!(
        (&row["before"], &row["after"]),
        (&Value::Null, &Value::Null)
    );
}

#[tokio::test]
async fn what_is_wrong_is_said_where_it_belongs() {
    let bench = Bench::new(false).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    line.say(json!({"do": "live", "req": 1, "tracks": [3, 4]}))
        .await;
    let mut codes = Vec::new();
    for _ in 0..2 {
        let error = line.said().await;
        assert_eq!((&error["say"], &error["req"]), (&json!("error"), &json!(1)));
        codes.push((error["track"].clone(), error["error"]["code"].clone()));
    }
    codes.sort_by_key(|(track, _)| track.as_u64());
    let expected = [
        (json!(3), json!("media.camera_off")),
        (json!(4), json!("media.track_not_open")),
    ];
    assert_eq!(codes, expected);
    line.say(json!({"do": "goto", "req": 2, "tracks": [3], "at": "now"}))
        .await;
    assert_eq!(line.said().await["error"]["code"], "media.bad_time");

    // A message nobody understands ends the connection, and so does a stranger.
    line.say(json!({"do": "dance"})).await;
    let error = line.said().await;
    assert_eq!(
        (&error["error"]["code"], error.get("track")),
        (&json!("media.bad_message"), None)
    );
    assert!(soon(line.0.receive()).await.is_err());

    let (stranger, _folder) = testing::node(ServiceKind::Management);
    let mut line = bench.connect(&stranger).await;
    assert_eq!(line.said().await["error"]["code"], "media.not_accepted");
    let closed = soon(line.0.receive()).await.unwrap_err();
    assert_eq!(
        (closed.code, closed.reason.as_str()),
        (4000, "media.not_accepted")
    );
}
