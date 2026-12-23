//! Sound and metadata beside the video.

use bh_archive::PartKind;
use bh_model::stream::StreamKind;

use super::*;
use crate::testing::{beside, empty_document, frame};
use crate::{PartSetup, PartState};

const SOUND_ID: &str = "16fd2706-8baf-433b-82eb-8c7fada847da";
const METADATA_ID: &str = "886313e1-3b8a-4372-9b90-0c9aee199e5d";
const SOUND: &str = "microphone:0";
const METADATA: &str = "metadata:0";

fn both() -> Vec<PartSetup> {
    let part = |id, key: &str, kind| PartSetup {
        id: StreamId::parse(id).unwrap(),
        key: key.into(),
        kind,
    };
    vec![
        part(SOUND_ID, SOUND, StreamKind::Sound),
        part(METADATA_ID, METADATA, StreamKind::Metadata),
    ]
}

fn with_sound(mut rule: Rule) -> Rule {
    rule.record.sound = true;
    rule
}

impl Scene {
    fn put(&self, rule: Rule, parts: Vec<PartSetup>) {
        let mut setup = self.setup(vec![rule]);
        setup.parts = parts;
        self.pipeline.put_camera(setup);
    }

    fn parts(&self) -> Vec<PartState> {
        self.pipeline.state(&sensor()).unwrap().parts
    }

    /// The times of what is in the files of a part, which have no gap.
    fn recorded(&self, id: &str, kind: PartKind) -> Vec<u32> {
        let id = StreamId::parse(id).unwrap();
        let server = ServerId::parse(ID).unwrap();
        let key = StreamKey::of_part(&server, &sensor(), &id, kind);
        let spans = self.archive.timeline(&key, shown(0), shown(90_000));
        assert_eq!(spans.len(), 1, "{spans:?}");
        let mut reader = self.archive.reader(key);
        assert_eq!(
            reader.seek(spans[0].from).unwrap(),
            Found::At(spans[0].from)
        );
        std::iter::from_fn(|| reader.read().unwrap())
            .map(|frame| number_at(frame.time))
            .collect()
    }
}

async fn soon() {
    sleep(Duration::from_millis(1)).await;
}

#[tokio::test(start_paused = true)]
async fn they_have_the_seconds_before_and_after_like_the_video() {
    let scene = Scene::new(vec![]).await;
    scene.put(with_sound(shipped()), both());
    soon().await;
    let mut events = scene.pipeline.motion_events();
    scene.camera.play(1_000, 300).await;
    assert!(
        scene
            .parts()
            .iter()
            .all(|part| part.stream.recording.is_none())
    );
    scene.camera.play(100, 6_000).await;
    for part in scene.parts() {
        assert_eq!(part.stream.phase, Phase::Running);
        assert!(part.stream.recording.unwrap().is_on && part.given_up.is_none());
    }
    scene.camera.play(700, 300).await;
    let on = number_at(events.recv().await.unwrap().at);
    let off = number_at(events.recv().await.unwrap().at);
    scene.pipeline.shutdown();

    let sound = scene.recorded(SOUND_ID, PartKind::Sound);
    assert_eq!(sound[0], on - 250);
    let last = *sound.last().unwrap();
    assert!((off + 247..=off + 253).contains(&last), "{last}, {off}");
    let count = u32::try_from(sound.len()).unwrap();
    assert_eq!(count, last - sound[0] + 1);
    let documents = scene.recorded(METADATA_ID, PartKind::Metadata);
    assert_eq!(documents[0], (on - 250).next_multiple_of(25));
    assert!(documents.windows(2).all(|two| two[1] - two[0] == 25));
}

#[tokio::test(start_paused = true)]
async fn they_open_after_the_video_and_close_with_their_rule() {
    let scene = Scene::new(vec![]).await;
    scene.pipeline.remove_camera(&sensor());
    let broken = || scene.camera.broken.lock().unwrap();
    broken().insert("large".into(), Fault::NetUnreachable);
    scene.camera.order.lock().unwrap().clear();
    scene.put(with_sound(always()), both());
    sleep(Duration::from_millis(500)).await;
    assert!(scene.camera.order.lock().unwrap().is_empty());
    broken().clear();
    sleep(Duration::from_secs(3)).await;
    let order = scene.camera.order.lock().unwrap().clone();
    assert_eq!((order.len(), order[0].as_str()), (3, "large"));
    assert!(scene.camera.is_running(SOUND) && scene.camera.is_running(METADATA));

    // Only the sound goes, and at once.
    scene.put(always(), both().split_off(1));
    soon().await;
    assert!(!scene.camera.has_session(SOUND));
    assert!(scene.camera.is_running("large") && scene.camera.is_running(METADATA));
    assert_eq!(scene.camera.order.lock().unwrap().len(), 3);
    assert_eq!(scene.parts().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn they_are_given_up_for_video_that_finds_no_session() {
    let scene = Scene::new(vec![]).await;
    *scene.camera.limit.lock().unwrap() = Some(3);
    let mut setup = with_other(&scene, "spare", Codec::H264);
    setup.rules = vec![with_sound(always())].into();
    setup.parts = both();
    scene.pipeline.put_camera(setup);
    soon().await;
    let has = |stream: &str| scene.camera.has_session(stream);
    assert!(has("large") && has(SOUND) && has(METADATA));
    let starts = scene.starts();

    let viewer = scene.pipeline.view(&sensor(), &other()).unwrap();
    soon().await;
    assert!(!has(SOUND) && !has(METADATA) && !has("spare"));
    sleep(Duration::from_secs(3)).await;
    assert!(scene.camera.is_running("spare") && scene.camera.is_running("large"));
    // The other stream is the only one that began.
    assert_eq!(scene.starts(), starts + 1);
    for part in scene.parts() {
        assert_eq!(part.given_up.unwrap().code, "pipeline.part_given_up");
        assert!(part.stream.recording.is_none());
    }

    drop(viewer);
    sleep(Duration::from_secs(301)).await;
    assert!(has(SOUND) && has(METADATA) && !has("spare"));
    assert!(scene.parts().iter().all(|part| part.given_up.is_none()));
}

#[tokio::test(start_paused = true)]
async fn a_broken_or_late_packet_costs_only_itself() {
    let scene = Scene::new(vec![]).await;
    scene.put(with_sound(always()), both());
    soon().await;
    scene.camera.play(50, 300).await;
    scene.camera.send(SOUND, frame(50, 300));
    scene.camera.send(SOUND, beside(SOUND, 45).unwrap());
    scene.camera.send(METADATA, beside(SOUND, 50).unwrap());
    scene.camera.play(50, 300).await;
    let parts = scene.parts();
    let dropped: Vec<u64> = parts
        .iter()
        .map(|part| part.stream.counts.dropped)
        .collect();
    assert_eq!(dropped, [2, 1]);
    let state = scene.pipeline.state(&sensor()).unwrap();
    assert_eq!(state.streams[0].counts.frames, 100);
    assert_eq!(state.streams[0].counts.dropped, 0);
    scene.pipeline.shutdown();
    let sound = scene.recorded(SOUND_ID, PartKind::Sound);
    assert_eq!(sound, (0..100).collect::<Vec<u32>>());
    assert_eq!(
        scene.recorded(METADATA_ID, PartKind::Metadata),
        [0, 25, 50, 75]
    );
    assert_eq!(scene.timeline().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_document_without_content_is_only_counted() {
    let scene = Scene::new(vec![]).await;
    scene.put(always(), both().split_off(1));
    soon().await;
    let mut viewer = scene
        .pipeline
        .view(&sensor(), &StreamId::parse(METADATA_ID).unwrap())
        .unwrap();
    // The first documents say nothing, and so does one between others.
    scene.camera.silence(10).await;
    for number in 0..10 {
        scene.camera.send(METADATA, empty_document(number));
    }
    scene.camera.play(30, 300).await;
    scene.camera.send(METADATA, empty_document(40));
    scene.camera.play(20, 300).await;
    let counts = scene.parts()[0].stream.counts;
    assert_eq!((counts.frames, counts.empty, counts.dropped), (13, 11, 0));
    assert_eq!(viewer.next().await.unwrap().frame.arrival(), shown(25));
    scene.pipeline.shutdown();
    let documents = scene.recorded(METADATA_ID, PartKind::Metadata);
    assert_eq!(documents, [25, 50]);
}
