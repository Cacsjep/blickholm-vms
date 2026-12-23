//! What moves, live beside the video.

use std::time::Instant;

use tokio::time::sleep;

use super::*;
use crate::testing::CELLS;

impl Line {
    /// The next message about motion.
    async fn moved(&mut self) -> Value {
        soon(async {
            loop {
                if let Message::Text(text) = self.0.receive().await.unwrap() {
                    let answer: Value = serde_json::from_str(&text).unwrap();
                    if answer["say"] == "motion" {
                        return answer;
                    }
                }
            }
        })
        .await
    }
}

impl Bench {
    async fn until_watched_by(&self, count: usize) {
        soon(async {
            while self.cameras.watchers() != count {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    }
}

#[tokio::test]
async fn motion_is_watched_only_while_a_viewer_wants_it() {
    let bench = Bench::new(true).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    line.say(json!({"do": "live", "req": 1, "tracks": [3]}))
        .await;
    assert!(line.next().await.is_ok());
    assert_eq!(bench.cameras.watchers(), 0);

    let motion = |on: bool| json!({"do": "motion", "tracks": [3], "on": on});
    line.say(motion(true)).await;
    let mut said = line.moved().await;
    let time = said["time"].take();
    assert!(stamp::read(time.as_str().unwrap()).is_ok());
    let cells = bh_ws::base64(&CELLS);
    let expected = json!({
        "say": "motion", "track": 3, "time": null, "on": true, "value": 60, "cells": cells,
    });
    assert_eq!(said, expected);
    // Asked for again it is still one.
    line.say(motion(true)).await;
    line.moved().await;
    line.moved().await;
    assert_eq!(bench.cameras.watchers(), 1);
    line.say(motion(false)).await;
    bench.until_watched_by(0).await;

    line.say(motion(true)).await;
    bench.until_watched_by(1).await;
    line.say(json!({"do": "stop", "tracks": [3]})).await;
    bench.until_watched_by(0).await;

    line.open().await;
    line.say(motion(true)).await;
    bench.until_watched_by(1).await;
    // The viewer leaves without a word.
    drop(line);
    bench.until_watched_by(0).await;
}

#[tokio::test]
async fn motion_is_said_a_few_times_a_second() {
    let bench = Bench::new(true).await;
    let mut line = bench.connect(&bench.asks).await;
    line.open().await;
    let since = Instant::now();
    line.say(json!({"do": "motion", "tracks": [3, 4], "on": true}))
        .await;
    assert_eq!(line.said().await["error"]["code"], "media.track_not_open");
    // The camera has something new every 20 ms.
    for _ in 0..5 {
        line.moved().await;
    }
    assert!(since.elapsed() >= Duration::from_millis(600));
}
