use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bh_archive::{Found, GapReason, Reader, Span, SpanKind, Storage, StreamKey};
use bh_driver::{Fault, Transport};
use bh_model::id::{RuleId, SensorId, ServerId, StorageId, StreamId};
use bh_model::name::DisplayName;
use bh_model::number::Days;
use bh_model::rule::{Rule, While};
use bh_model::stream::Codec;
use tokio::time::sleep;

use crate::testing::{FakeCamera, Folder, at, number_at, shown};
use crate::{CameraSetup, NeededBy, Phase, Pipeline, Sensitivity, StreamSetup, Threshold, Uses};

mod parts;
mod pictures;

const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const OTHER: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

struct Scene {
    archive: Arc<Storage>,
    camera: Arc<FakeCamera>,
    pipeline: Pipeline,
    /// Removed last.
    _folder: Folder,
}

impl Drop for Scene {
    /// Closes the files, so that the folder can be removed.
    fn drop(&mut self) {
        self.pipeline.shutdown();
    }
}

fn sensor() -> SensorId {
    SensorId::parse(ID).unwrap()
}

fn stream() -> StreamId {
    StreamId::parse(ID).unwrap()
}

fn shipped() -> Rule {
    Rule::shipped(RuleId::parse(ID).unwrap())
}

fn always() -> Rule {
    Rule {
        lasts: While::Always,
        ..shipped()
    }
}

impl Scene {
    async fn new(rules: Vec<Rule>) -> Self {
        Self::with(rules, Pipeline::new()).await
    }

    async fn with(rules: Vec<Rule>, pipeline: Pipeline) -> Self {
        let folder = Folder::new();
        let archive = Storage::open(folder.path()).unwrap();
        let scene = Self {
            archive,
            camera: Arc::default(),
            pipeline,
            _folder: folder,
        };
        let name = DisplayName::parse("Disk").unwrap();
        let days = Days::new(30).unwrap();
        let id = StorageId::parse(ID).unwrap();
        scene
            .pipeline
            .put_storage(id, name, days, scene.archive.clone())
            .unwrap();
        scene.pipeline.put_camera(scene.setup(rules));
        sleep(Duration::from_millis(1)).await;
        scene
    }

    fn setup(&self, rules: Vec<Rule>) -> CameraSetup {
        CameraSetup {
            server: ServerId::parse(ID).unwrap(),
            sensor: sensor(),
            device: self.camera.clone(),
            at: at(),
            transports: vec![Transport::Tcp],
            streams: vec![StreamSetup {
                id: stream(),
                key: "large".into(),
                always_runs: false,
                codec: Some(Codec::H264),
            }],
            uses: Uses {
                large: stream(),
                small: stream(),
                live: stream(),
                live_small: stream(),
                analysis: stream(),
            },
            parts: vec![],
            rules: rules.into(),
            storage: StorageId::parse(ID).unwrap(),
            sensitivity: Sensitivity::USUAL,
            threshold: Threshold::USUAL,
        }
    }

    fn phase(&self) -> Phase {
        self.pipeline.state(&sensor()).unwrap().streams[0].phase
    }

    fn starts(&self) -> u32 {
        self.camera.starts.load(Ordering::Relaxed)
    }

    fn key(&self) -> StreamKey {
        StreamKey::new(ID, ID, ID).unwrap()
    }

    fn timeline(&self) -> Vec<Span> {
        self.archive.timeline(&self.key(), shown(0), shown(90_000))
    }

    /// Reads on from the start of a span to its end.
    fn count(&self, span: Span) -> usize {
        let mut reader: Reader = self.archive.reader(self.key());
        assert_eq!(reader.seek(span.from).unwrap(), Found::At(span.from));
        std::iter::from_fn(|| reader.read().unwrap())
            .take_while(|frame| frame.time < span.to)
            .count()
    }
}

#[tokio::test(start_paused = true)]
async fn a_stream_runs_only_while_somebody_needs_it() {
    let scene = Scene::new(vec![]).await;
    assert_eq!((scene.phase(), scene.starts()), (Phase::Ready, 0));

    let viewer = scene.pipeline.view(&sensor(), &stream()).unwrap();
    sleep(Duration::from_millis(1)).await;
    scene.camera.play(10, 300).await;
    assert_eq!((scene.phase(), scene.starts()), (Phase::Running, 1));
    let state = scene.pipeline.state(&sensor()).unwrap();
    assert_eq!(state.streams[0].needed_by, [NeededBy::Viewers(1)]);

    drop(viewer);
    sleep(Duration::from_secs(14)).await;
    assert!(scene.camera.is_running("large"));
    // Somebody comes back in time: no new start.
    let viewer = scene.pipeline.view(&sensor(), &stream()).unwrap();
    sleep(Duration::from_secs(60)).await;
    assert!(scene.camera.is_running("large"));
    assert_eq!(scene.starts(), 1);

    drop(viewer);
    sleep(Duration::from_millis(14_900)).await;
    assert!(scene.camera.is_running("large"));
    sleep(Duration::from_millis(200)).await;
    assert!(!scene.camera.is_running("large"));
    assert_eq!(scene.phase(), Phase::Ready);

    // The last picture is still known, and is no live one.
    let mut viewer = scene.pipeline.view(&sensor(), &stream()).unwrap();
    assert_eq!(viewer.last_known().unwrap().arrival(), shown(0));
    sleep(Duration::from_millis(1)).await;
    assert_eq!(scene.starts(), 2);
    scene.camera.play(20, 300).await;
    let first = viewer.next().await.unwrap();
    assert_eq!(first.frame.arrival(), shown(25));
    assert_eq!(scene.camera.prepared.load(Ordering::Relaxed), 1);
}

#[tokio::test(start_paused = true)]
async fn a_viewer_who_joins_gets_a_key_frame_first() {
    let scene = Scene::new(vec![always()]).await;
    scene.camera.play(40, 300).await;
    let mut viewer = scene.pipeline.view(&sensor(), &stream()).unwrap();
    for number in 25..40 {
        let viewed = viewer.next().await.unwrap();
        assert_eq!(viewed.frame.arrival(), shown(number));
        assert_eq!(viewed.frame.is_key_frame(), number == 25);
        assert!(viewed.is_past && !viewed.skipped_before);
    }
    scene.camera.play(1, 300).await;
    assert!(!viewer.next().await.unwrap().is_past);
    scene.pipeline.remove_camera(&sensor());
    assert!(viewer.next().await.is_none());
    assert!(scene.pipeline.view(&sensor(), &stream()).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_slow_viewer_costs_only_itself() {
    let scene = Scene::new(vec![always()]).await;
    let mut slow = scene.pipeline.view(&sensor(), &stream()).unwrap();
    let mut quick = scene.pipeline.view(&sensor(), &stream()).unwrap();
    for number in 0..1_000 {
        scene.camera.play(1, 300).await;
        let viewed = quick.next().await.unwrap();
        assert_eq!(viewed.frame.arrival(), shown(number));
    }
    // It gets what fitted in, and goes on with a key frame.
    let mut last = 0;
    for number in 0..160 {
        last = number_at(slow.next().await.unwrap().frame.arrival());
        assert_eq!(last, number);
    }
    scene.camera.play(30, 300).await;
    let next = slow.next().await.unwrap();
    assert!(next.skipped_before && next.frame.is_key_frame());
    assert!(number_at(next.frame.arrival()) > last + 1);

    scene.pipeline.shutdown();
    let spans = scene.timeline();
    assert_eq!(spans.len(), 1, "{spans:?}");
    assert_eq!(scene.count(spans[0]), 1_030);
}

#[tokio::test(start_paused = true)]
async fn motion_is_recorded_with_the_seconds_before_and_after() {
    let scene = Scene::new(vec![shipped()]).await;
    let mut events = scene.pipeline.motion_events();
    scene.camera.play(1_000, 300).await;
    let state = scene.pipeline.state(&sensor()).unwrap();
    assert!(state.streams[0].recording.is_none() && !state.motion.is_on);

    scene.camera.play(100, 6_000).await;
    let state = scene.pipeline.state(&sensor()).unwrap();
    assert!(state.motion.is_on && state.motion.value > 50);
    let recording = state.streams[0].recording.clone().unwrap();
    assert!(recording.is_on && recording.error.is_none());
    assert_eq!(recording.storage, "Disk");

    scene.camera.play(700, 300).await;
    let state = scene.pipeline.state(&sensor()).unwrap();
    assert!(!state.streams[0].recording.clone().unwrap().is_on);
    let (on, off) = (events.recv().await.unwrap(), events.recv().await.unwrap());
    assert!(on.is_on && !off.is_on && events.try_recv().is_err());
    assert!((1_000..1_015).contains(&number_at(on.at)));
    assert!((1_150..1_200).contains(&number_at(off.at)));

    scene.pipeline.shutdown();
    let spans = scene.timeline();
    assert_eq!(spans.len(), 1, "{spans:?}");
    // The key frame before the tenth second before.
    assert_eq!(spans[0].from, shown(750));
    let end = number_at(off.at) + 250;
    assert!((end - 2..=end + 3).contains(&number_at(spans[0].to)));
    let expected = usize::try_from(number_at(spans[0].to) - 750).unwrap();
    assert_eq!(scene.count(spans[0]), expected);
    let after = scene
        .archive
        .reader(scene.key())
        .seek(shown(1_790))
        .unwrap();
    assert!(matches!(
        after,
        Found::Gap {
            reason: Some(GapReason::NoMotion),
            ..
        }
    ));
    // The marks for the timeline.
    let motion = scene
        .archive
        .motion(&scene.key(), shown(0), shown(9_000))
        .unwrap();
    assert_eq!((motion.len(), motion[0].from), (1, shown(1_000)));
    assert!(motion[0].to >= off.at && motion[0].level > 50);
}

#[tokio::test(start_paused = true)]
async fn motion_that_comes_back_soon_leaves_no_gap() {
    let scene = Scene::new(vec![shipped()]).await;
    scene.camera.play(500, 300).await;
    scene.camera.play(50, 6_000).await;
    scene.camera.play(400, 300).await;
    let state = scene.pipeline.state(&sensor()).unwrap();
    assert!(!state.streams[0].recording.clone().unwrap().is_on);
    scene.camera.play(50, 6_000).await;
    scene.pipeline.shutdown();
    let spans = scene.timeline();
    assert_eq!(spans.len(), 1, "{spans:?}");
    assert_eq!((spans[0].from, spans[0].to), (shown(250), shown(1_000)));
    assert_eq!(scene.count(spans[0]), 750);
}

#[tokio::test(start_paused = true)]
async fn a_lost_stream_is_made_again_and_the_gap_has_its_reason() {
    let scene = Scene::new(vec![always()]).await;
    scene.camera.play(50, 300).await;
    scene.camera.lose("large");
    sleep(Duration::from_millis(1)).await;
    let state = scene.pipeline.state(&sensor()).unwrap().streams.remove(0);
    assert_eq!(state.phase, Phase::Waiting);
    assert_eq!(state.error.unwrap().code, "driver.net.lost");
    assert!(state.again_in.unwrap() >= Duration::from_millis(900));
    scene.camera.silence(75).await;
    assert_eq!((scene.phase(), scene.starts()), (Phase::Running, 2));
    scene.camera.play(50, 300).await;
    // A person asks, and nothing waits for the pause.
    scene.camera.lose("large");
    sleep(Duration::from_millis(1)).await;
    scene.pipeline.try_now(&sensor()).unwrap();
    sleep(Duration::from_millis(1)).await;
    assert_eq!(scene.phase(), Phase::Running);

    scene.pipeline.shutdown();
    let kinds: Vec<SpanKind> = scene.timeline().iter().map(|span| span.kind).collect();
    let lost = SpanKind::Gap(Some(GapReason::StreamLost));
    assert_eq!(kinds, [SpanKind::Recorded, lost, SpanKind::Recorded]);
}

#[tokio::test(start_paused = true)]
async fn rules_change_while_the_stream_runs() {
    let scene = Scene::new(vec![always()]).await;
    let viewer = scene.pipeline.view(&sensor(), &stream()).unwrap();
    scene.camera.play(50, 300).await;
    scene.pipeline.put_camera(scene.setup(vec![]));
    scene.camera.play(50, 300).await;
    let state = scene.pipeline.state(&sensor()).unwrap();
    assert!(state.streams[0].recording.is_none());
    assert_eq!((scene.phase(), scene.starts()), (Phase::Running, 1));
    drop(viewer);
    scene.pipeline.shutdown();
    let spans = scene.timeline();
    assert_eq!(spans.len(), 1);
    assert!((49..=51).contains(&scene.count(spans[0])));
}

#[tokio::test(start_paused = true)]
async fn motion_is_looked_for_while_a_page_shows_it() {
    let scene = Scene::new(vec![]).await;
    let mut watch = scene.pipeline.watch_motion(&sensor()).unwrap();
    scene.camera.play(200, 300).await;
    assert_eq!(scene.starts(), 1);
    scene.camera.play(50, 6_000).await;
    let motion = watch.next().await.unwrap();
    assert!(motion.is_on && motion.value > 50 && watch.now() == motion);
    drop(watch);
    sleep(Duration::from_secs(16)).await;
    assert!(!scene.camera.is_running("large"));
}

fn other() -> StreamId {
    StreamId::parse(OTHER).unwrap()
}

/// The camera with a second stream.
fn with_other(scene: &Scene, key: &str, codec: Codec) -> CameraSetup {
    let mut setup = scene.setup(vec![]);
    setup.streams.push(StreamSetup {
        id: other(),
        key: key.into(),
        always_runs: false,
        codec: Some(codec),
    });
    setup
}

#[tokio::test(start_paused = true)]
async fn a_stream_with_an_unknown_codec_waits_for_a_change() {
    let scene = Scene::new(vec![]).await;
    let fault = Fault::StreamCodecUnsupported {
        stream: "jpeg".into(),
        codec: "JPEG".into(),
        supported: vec!["H.264".into()],
    };
    let broken = || scene.camera.broken.lock().unwrap();
    broken().insert("jpeg".into(), fault);
    let mut setup = with_other(&scene, "jpeg", Codec::Mjpeg);
    setup.uses.live_small = other();
    let prepared = || scene.camera.prepared.load(Ordering::Relaxed);
    let state = || scene.pipeline.state(&sensor()).unwrap().streams.remove(1);

    let before = prepared();
    // The same set-up again is no change.
    for _ in 0..2 {
        scene.pipeline.put_camera(setup.clone());
        sleep(Duration::from_secs(86_400)).await;
        let found = state();
        assert_eq!((found.phase, found.again_in), (Phase::Unusable, None));
        assert_eq!(found.error.unwrap().code, "driver.stream.codec_unsupported");
        assert_eq!(prepared(), before + 2);
    }

    broken().clear();
    setup.streams[1].codec = Some(Codec::H264);
    scene.pipeline.put_camera(setup);
    sleep(Duration::from_millis(1)).await;
    assert_eq!((state().phase, state().error), (Phase::Ready, None));
    // The other stream did not notice.
    assert_eq!(prepared(), before + 3);
}

#[tokio::test(start_paused = true)]
async fn only_streams_with_a_use_are_kept_ready() {
    let scene = Scene::new(vec![]).await;
    let mut setup = with_other(&scene, "spare", Codec::H265);
    scene.pipeline.put_camera(setup.clone());
    sleep(Duration::from_secs(60)).await;
    let phase = || scene.pipeline.state(&sensor()).unwrap().streams[1].phase;
    let has_session = || scene.camera.has_session("spare");
    assert_eq!((phase(), has_session()), (Phase::Idle, false));
    assert!(scene.camera.has_session("large"));

    // Who asks for it gets it, and afterwards it is given up.
    let viewer = scene.pipeline.view(&sensor(), &other()).unwrap();
    sleep(Duration::from_millis(1)).await;
    assert!(scene.camera.is_running("spare"));
    drop(viewer);
    sleep(Duration::from_secs(16)).await;
    assert_eq!((phase(), has_session()), (Phase::Idle, false));

    // It gets a use and loses it again, while the camera stays connected.
    let before = scene.camera.prepared.load(Ordering::Relaxed);
    for (live, expected) in [(other(), Phase::Ready), (stream(), Phase::Idle)] {
        setup.uses.live = live;
        scene.pipeline.put_camera(setup.clone());
        sleep(Duration::from_millis(1)).await;
        assert_eq!(phase(), expected);
        assert_eq!(has_session(), expected == Phase::Ready);
    }
    assert_eq!(scene.camera.prepared.load(Ordering::Relaxed), before + 1);
}
