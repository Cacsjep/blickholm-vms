//! What `bh-session` needs to show live video and recordings, fulfilled with the pipeline.

use std::sync::Arc;

use bh_media::Frame;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::{RuleId, SensorId, StreamId};
use bh_pipeline::{NeededBy, PartState, StreamState};
use bh_session::{
    Camera, DetectedBy, Line, Motion, MotionViewer, Moved, Needed, OpenStorage, Phase, Recording,
    Running, RunningStream, Upcoming, Viewed, Viewer,
};

use crate::cameras::{Cameras, LineState};
use crate::management::Belonging;

impl bh_session::Belonging for Belonging {
    fn is_ours(&self, shown: &Fingerprint) -> bool {
        Self::is_ours(self, shown)
    }
}

impl bh_session::Cameras for Cameras {
    fn camera(&self, sensor: &SensorId) -> Option<Camera> {
        let known = Self::camera(self, sensor)?;
        Some(Camera {
            sensor: known.sensor,
            streams: known.streams,
            line: match known.line {
                LineState::Off => Line::Off,
                LineState::Connecting { step } => Line::Connecting { step: step.name() },
                LineState::Failed {
                    step,
                    why,
                    again_at,
                } => Line::Failed {
                    step: step.map(|step| step.name()),
                    why,
                    again_at,
                },
                LineState::Connected(_) => Line::Connected,
            },
        })
    }

    fn running(&self, sensor: &SensorId) -> Option<Running> {
        let state = self.pipeline().state(sensor).ok()?;
        Some(Running {
            motion: Motion {
                on: state.motion.is_on,
                value: state.motion.value,
                threshold: state.threshold,
                detected_by: Some(match state.detected_by {
                    bh_pipeline::DetectedBy::Pictures => DetectedBy::Pictures,
                    bh_pipeline::DetectedBy::FrameSizes => DetectedBy::FrameSizes,
                }),
                detected_why: state.detected_why,
            },
            streams: state.streams.into_iter().map(running).collect(),
            parts: state.parts.into_iter().map(running_part).collect(),
        })
    }

    fn view(&self, sensor: &SensorId, stream: &StreamId) -> Option<Box<dyn Viewer>> {
        let viewer = self.pipeline().view(sensor, stream).ok()?;
        Some(Box::new(Watching(viewer)))
    }

    fn watch_motion(&self, sensor: &SensorId) -> Option<Box<dyn MotionViewer>> {
        Some(Box::new(Moving {
            watch: self.pipeline().watch_motion(sensor).ok()?,
            cameras: self.clone(),
            sensor: sensor.clone(),
        }))
    }

    fn storages(&self) -> Vec<OpenStorage> {
        self.shelves()
    }
}

fn running(state: StreamState) -> RunningStream {
    RunningStream {
        stream: state.stream,
        phase: match state.phase {
            bh_pipeline::Phase::Idle => Phase::Idle,
            bh_pipeline::Phase::Preparing => Phase::Preparing,
            bh_pipeline::Phase::Ready => Phase::Ready,
            bh_pipeline::Phase::Starting => Phase::Starting,
            bh_pipeline::Phase::Running => Phase::Running,
            bh_pipeline::Phase::Waiting => Phase::Waiting,
            bh_pipeline::Phase::Unusable => Phase::Unusable,
        },
        step: state.step,
        error: state.error,
        again_in: state.again_in,
        needed_by: state.needed_by.iter().map(needed).collect(),
        recording: state.recording.map(|recording| Recording {
            storage: recording.storage,
            is_on: recording.is_on,
            error: recording.error,
        }),
        transport: state.transport.map(|way| way.to_string()),
        transport_error: state.transport_changed,
        frames: state.counts.frames,
        bytes: state.counts.bytes,
        lost: state.counts.lost,
        dropped: state.counts.dropped,
        empty: state.counts.empty,
        ended: state.counts.ended,
        given_up: None,
    }
}

fn running_part(part: PartState) -> RunningStream {
    RunningStream {
        given_up: part.given_up,
        ..running(part.stream)
    }
}

fn needed(by: &NeededBy) -> Needed {
    let text = |rule: &RuleId| rule.as_str().to_owned();
    match by {
        NeededBy::Recording(rule) => Needed::Recording { rule: text(rule) },
        NeededBy::SecondsBefore(rule) => Needed::SecondsBefore { rule: text(rule) },
        NeededBy::Motion => Needed::Motion,
        NeededBy::Viewers(count) => Needed::Viewers { count: *count },
        NeededBy::Always => Needed::Always,
    }
}

struct Watching(bh_pipeline::Viewer);

impl Viewer for Watching {
    fn next(&mut self) -> Upcoming<'_> {
        Box::pin(async move {
            let viewed = self.0.next().await?;
            Some(Viewed {
                frame: viewed.frame,
                skipped_before: viewed.skipped_before,
                is_past: viewed.is_past,
            })
        })
    }

    fn last_known(&self) -> Option<Arc<Frame>> {
        self.0.last_known().cloned()
    }
}

struct Moving {
    watch: bh_pipeline::MotionWatch,
    cameras: Cameras,
    sensor: SensorId,
}

impl MotionViewer for Moving {
    fn next(&mut self) -> Upcoming<'_, Moved> {
        Box::pin(async move {
            self.watch.next().await?;
            // The cells are kept before the value is said, so they are not older than it.
            let state = self.cameras.pipeline().state(&self.sensor).ok()?;
            Some(Moved {
                on: state.motion.is_on,
                value: state.motion.value,
                cells: state.cells.map(|cells| cells.0.to_vec()),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bh_node::testing::soon;
    use bh_session::Cameras as _;
    use tokio::time::sleep;

    use super::*;
    use crate::config::World;
    use crate::testing::{LARGE, METADATA, Rig, SENSOR, SOUND, handed, with_parts};

    #[tokio::test]
    async fn a_camera_of_the_pipeline_can_be_watched() {
        let rig = Rig::new();
        let mut world = World::default();
        world.take(handed(1, true, rig.puts()));
        rig.cameras.apply(world).await;
        let cameras: &dyn bh_session::Cameras = &rig.cameras;
        let sensor = SensorId::parse(SENSOR).unwrap();
        let stream = StreamId::parse(LARGE).unwrap();
        let mut viewer = soon(async {
            loop {
                match cameras.view(&sensor, &stream) {
                    Some(viewer) => return viewer,
                    None => sleep(Duration::from_millis(5)).await,
                }
            }
        })
        .await;
        let first = soon(viewer.next()).await.unwrap();
        assert!(first.frame.is_key_frame());
        let camera = cameras.camera(&sensor).unwrap();
        assert!(matches!(camera.line, Line::Connected) && camera.streams.len() == 2);

        let state = cameras.running(&sensor).unwrap();
        let of_it = state.streams.iter().find(|one| one.stream == stream);
        let of_it = of_it.unwrap();
        assert_eq!(of_it.phase, Phase::Running);
        assert!(of_it.needed_by.contains(&Needed::Viewers { count: 1 }));
        assert_eq!(cameras.storages().len(), 1);
        drop(viewer);
        rig.cameras.end().await;
        assert!(rig.cameras.running(&sensor).is_none());
    }

    #[tokio::test]
    async fn motion_is_looked_for_while_somebody_watches_it() {
        let rig = Rig::new();
        let mut world = World::default();
        world.take(handed(1, true, rig.puts()));
        // Without a rule nobody else needs the camera.
        world.rules.clear();
        rig.cameras.apply(world).await;
        let cameras: &dyn bh_session::Cameras = &rig.cameras;
        let sensor = SensorId::parse(SENSOR).unwrap();
        let until = async |is_needed: bool| {
            soon(async {
                loop {
                    let running = cameras.running(&sensor);
                    let is_so = running.is_some_and(|running| {
                        let mut all = running.streams.iter();
                        all.any(|one| one.needed_by.contains(&Needed::Motion)) == is_needed
                    });
                    if is_so {
                        return;
                    }
                    sleep(Duration::from_millis(5)).await;
                }
            })
            .await;
        };
        until(false).await;
        let mut viewer = cameras.watch_motion(&sensor).unwrap();
        until(true).await;
        let moved = soon(viewer.next()).await.unwrap();
        // This server has no worker, so nothing looks at pictures.
        assert!(moved.value <= 100 && moved.cells.is_none());
        let motion = cameras.running(&sensor).unwrap().motion;
        assert_eq!(motion.detected_by, Some(DetectedBy::FrameSizes));
        drop(viewer);
        until(false).await;
        rig.cameras.end().await;
        assert!(cameras.watch_motion(&sensor).is_none());
    }

    #[tokio::test]
    async fn only_a_part_that_is_recorded_can_be_watched() {
        let rig = Rig::new();
        let mut world = World::default();
        world.take(handed(1, true, rig.puts()));
        with_parts(&mut world, false);
        rig.cameras.apply(world).await;
        let cameras: &dyn bh_session::Cameras = &rig.cameras;
        let sensor = SensorId::parse(SENSOR).unwrap();
        let metadata = StreamId::parse(METADATA).unwrap();
        let viewer = soon(async {
            loop {
                match cameras.view(&sensor, &metadata) {
                    Some(viewer) => return viewer,
                    None => sleep(Duration::from_millis(5)).await,
                }
            }
        })
        .await;
        let parts = cameras.running(&sensor).unwrap().parts;
        assert_eq!((parts.len(), &parts[0].stream), (1, &metadata));
        let sound = StreamId::parse(SOUND).unwrap();
        assert!(cameras.view(&sensor, &sound).is_none());
        drop(viewer);
        rig.cameras.end().await;
    }
}
