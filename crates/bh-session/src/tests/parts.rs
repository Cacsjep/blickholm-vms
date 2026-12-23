//! Sound and metadata beside the video.

use bh_http::Access;
use bh_http::ws::Sender;
use bh_media::{Codec, Format, FrameKind, StreamConfig};
use tokio::sync::mpsc;

use super::*;
use crate::message::Say;
use crate::out::{Common, Out, Picture};
use crate::testing::DOCUMENT;

/// What came, in its order, without the states.
#[derive(Default)]
struct Came {
    answers: Vec<Value>,
    frames: Vec<FrameHeader>,
}

impl Came {
    fn of(&self, kind: FrameKind) -> Vec<&FrameHeader> {
        let all = self.frames.iter();
        all.filter(|frame| frame.kind == kind).collect()
    }

    fn configs(&self) -> Vec<&Value> {
        let all = self.answers.iter();
        all.filter(|answer| answer["say"] == "config").collect()
    }
}

impl Line {
    /// Everything until `is_enough`.
    async fn hear(&mut self, is_enough: impl Fn(&Came) -> bool) -> Came {
        let mut came = Came::default();
        while !is_enough(&came) {
            match soon(self.0.receive()).await.unwrap() {
                Message::Text(text) => {
                    let answer: Value = serde_json::from_str(&text).unwrap();
                    if answer["say"] != "state" {
                        came.answers.push(answer);
                    }
                }
                Message::Binary(bytes) => {
                    let (header, data) = FrameHeader::split(&bytes).unwrap();
                    if header.kind == FrameKind::Metadata {
                        assert_eq!(data, DOCUMENT);
                    }
                    came.frames.push(header);
                }
            }
        }
        came
    }
}

fn is_over(came: &Came) -> bool {
    came.answers.iter().any(|answer| answer["say"] == "end")
}

fn since_start(frame: &FrameHeader) -> i64 {
    frame.time.get() - START
}

fn numbers(frames: &[&FrameHeader], step: i64) -> Vec<i64> {
    let all = frames.iter();
    all.map(|frame| since_start(frame) / step).collect()
}

#[tokio::test]
async fn recorded_parts_come_in_step_with_the_video() {
    let bench = Bench::new(false).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    line.say(json!({"do": "parts", "tracks": [3], "sound": true, "metadata": true}))
        .await;
    line.say(json!({"do": "play", "req": 1, "tracks": [3], "from": at(30)}))
        .await;
    line.say(json!({"do": "more", "track": 3, "bytes": 1_000_000}))
        .await;
    let came = line.hear(is_over).await;

    // The camera has no microphone any more, so nothing is known of what was recorded.
    let sound = json!({"kind": "sound", "codec": null, "sample_rate": null, "channels": null});
    assert_eq!(came.answers[0]["say"], "parts");
    assert_eq!(came.answers[0]["parts"][0], sound);
    assert_eq!(came.answers[0]["parts"][1]["kind"], "metadata");
    let configs = came.configs();
    assert_eq!(configs.len(), 3, "{configs:?}");
    let sound = configs.iter().find(|one| one["kind"] == "sound").unwrap();
    assert_eq!(
        (&sound["codec"], &sound["sample_rate"], &sound["channels"]),
        (&json!("ulaw"), &json!(8_000), &json!(1))
    );

    let video = numbers(&came.of(FrameKind::Video), 40_000);
    assert_eq!(video, (25..100).collect::<Vec<_>>());
    let packets = came.of(FrameKind::Sound);
    // From the wanted moment on, and not from the start point before it.
    assert_eq!(numbers(&packets, 20_000), (60..199).collect::<Vec<_>>());
    assert_eq!(json!(packets[0].config), sound["config"]);
    assert_eq!((packets[0].request, packets[0].sequence), (1, 0));
    let documents = numbers(&came.of(FrameKind::Metadata), 1_000_000);
    assert_eq!(documents, [2, 3]);

    let mut shown = 0;
    for frame in &came.frames {
        let time = since_start(frame);
        if frame.kind == FrameKind::Video {
            shown = time;
        } else {
            // It belongs to the picture that comes next.
            assert!((shown..=shown + 40_000).contains(&time), "{time} {shown}");
        }
    }
}

#[tokio::test]
async fn sound_is_switched_on_while_the_video_goes_on() {
    let bench = Bench::new(false).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    line.say(json!({"do": "play", "req": 1, "tracks": [3], "from": at(0)}))
        .await;
    // Ten pictures of 6 bytes.
    line.say(json!({"do": "more", "track": 3, "bytes": 60}))
        .await;
    let came = line.hear(|came| came.frames.len() == 10).await;
    assert!(came.of(FrameKind::Sound).is_empty());

    // The page shows the picture 5 now.
    line.say(json!({"do": "parts", "tracks": [3], "sound": true, "from": at(5)}))
        .await;
    line.say(json!({"do": "more", "track": 3, "bytes": 1_000_000}))
        .await;
    let came = line.hear(is_over).await;
    let video = numbers(&came.of(FrameKind::Video), 40_000);
    assert_eq!(video, (10..100).collect::<Vec<_>>());
    let packets = numbers(&came.of(FrameKind::Sound), 20_000);
    assert_eq!(packets, (10..199).collect::<Vec<_>>());
    let configs = came.configs();
    assert_eq!(configs.len(), 1);
    assert_eq!(configs[0]["kind"], "sound");

    line.say(json!({"do": "parts", "tracks": [3, 4], "from": "now"}))
        .await;
    let came = line.hear(|came| came.answers.len() == 2).await;
    let codes: Vec<_> = came
        .answers
        .iter()
        .map(|answer| &answer["error"]["code"])
        .collect();
    assert_eq!(codes, ["media.bad_time", "media.track_not_open"]);
}

#[tokio::test]
async fn a_picture_of_a_moment_has_its_metadata() {
    let bench = Bench::new(false).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    line.say(json!({"do": "parts", "tracks": [3], "sound": true, "metadata": true}))
        .await;
    line.say(json!({"do": "goto", "req": 1, "tracks": [3], "at": at(30)}))
        .await;
    let is_whole = |came: &Came| {
        came.frames
            .last()
            .is_some_and(|one| one.flags.last_of_answer)
    };
    let came = line.hear(is_whole).await;
    assert_eq!(came.of(FrameKind::Video).len(), 14);
    assert_eq!(numbers(&came.of(FrameKind::Metadata), 1_000_000), [1]);
    assert!(came.of(FrameKind::Sound).is_empty());
}

#[tokio::test]
async fn live_metadata_comes_only_while_it_is_wanted() {
    let bench = Bench::new(true).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    line.say(json!({"do": "live", "req": 7, "tracks": [3]}))
        .await;
    let came = line.hear(|came| came.of(FrameKind::Video).len() == 5).await;
    assert!(came.of(FrameKind::Metadata).is_empty());
    let mut said = came.answers.iter();
    let parts = said.find(|answer| answer["say"] == "parts").unwrap();
    let kinds = parts["parts"].as_array().unwrap();
    assert_eq!((kinds.len(), &kinds[0]["kind"]), (1, &json!("metadata")));

    line.say(json!({"do": "parts", "tracks": [3], "metadata": true}))
        .await;
    let came = line
        .hear(|came| came.of(FrameKind::Metadata).len() == 3)
        .await;
    let configs = came.configs();
    assert_eq!(configs.len(), 1);
    assert_eq!(configs[0]["codec"], "onvif_metadata");
    let documents = came.of(FrameKind::Metadata);
    assert_eq!((documents[0].track, documents[0].request), (3, 7));
    // The first one is from before the viewer came.
    assert!(documents[0].flags.last_known_picture);
    assert!(!documents[1].flags.last_known_picture);
}

#[tokio::test]
async fn a_slow_viewer_loses_metadata_before_video() {
    let (sent, mut heard) = mpsc::channel(1);
    let server = Running::start(move |_| {
        let mut service = Service::new();
        let limits = Limits {
            message: 1024,
            queue: 256 * 1024,
            idle: Duration::from_secs(20),
        };
        let handler = move |_: Request, socket: WebSocket| {
            let sent = sent.clone();
            async move {
                let done = fill(socket.sender()).await;
                let _ = sent.send(done).await;
            }
        };
        let routes = service.routes();
        routes.websocket("/api/slow", Access::Peer, "Fills it.", limits, handler);
        service
    })
    .await;
    let (asks, _folder) = testing::node(ServiceKind::Management);
    let trust = Trust::Pinned(server.node.fingerprint());
    let client = asks.client();
    let opening = client.websocket(&server.address, "/api/slow", &trust, Limits::default());
    // It reads nothing.
    let _line = opening.await.unwrap();
    assert_eq!(soon(heard.recv()).await, Some((true, true)));
}

/// Whether a picture waits once the line is full, and whether metadata and motion are left out
/// then.
async fn fill(sender: Sender) -> (bool, bool) {
    let mut video = Out::new(1, sender, Arc::new(Common::default()));
    let mut metadata = video.beside(bh_archive::PartKind::Metadata);
    let config = StreamConfig::new(Codec::OnvifMetadata, Format::Data, Vec::new()).unwrap();
    let config = Arc::new(config);
    let data = vec![b' '; 16 * 1024];
    let picture = |bytes: usize| Picture {
        request: 1,
        flags: Flags::default(),
        time: UtcMicros::new(START).unwrap(),
        duration_micros: 0,
        config: &config,
        data: &data[..bytes],
    };
    let moved = Say::Motion {
        track: 1,
        time: None,
        on: true,
        value: 1,
        cells: None,
    };
    assert!(metadata.offer(&picture(10)).unwrap() && metadata.offer_say(&moved).unwrap());
    let while_waiting = Duration::from_millis(200);
    // Far more than the system holds on the way.
    for _ in 0..10_000 {
        let mut sending = std::pin::pin!(video.picture(picture(data.len())));
        let sent = tokio::time::timeout(while_waiting, &mut sending).await;
        if sent.is_err() {
            // There may be room for so little, but the picture was first.
            let is_taken =
                metadata.offer(&picture(10)).unwrap() || metadata.offer_say(&moved).unwrap();
            return (true, !is_taken);
        }
    }
    (false, false)
}
