//! What moves at a camera, for a page that draws it: value and cells, several times a second for
//! as long as the viewer wants it. That is always the camera as it is now, also while the track
//! shows a recording. The next one comes soon, so what does not fit through the line is left out.

use std::sync::Arc;
use std::time::Duration;

use bh_model::id::SensorId;
use bh_ws::base64;
use tokio::time::sleep;

use super::live::LOOK_AGAIN;
use super::message::Say;
use super::out::Out;
use super::{Cameras, Moved, Task, now, stamp};

/// Between two messages at least. Pictures are compared five times a second, and none of those is
/// to be missed; the sizes of the frames say something with each frame, which is too often.
const APART: Duration = Duration::from_millis(150);

/// Dropping the task ends the need for motion, so nothing is decoded for a viewer who has left.
pub(super) fn start(cameras: Arc<dyn Cameras>, sensor: SensorId, out: Out) -> Task {
    Task::spawn(async move {
        loop {
            if let Some(mut viewer) = cameras.watch_motion(&sensor) {
                while let Some(moved) = viewer.next().await {
                    if out.offer_say(&said(out.track, moved)).is_err() {
                        return;
                    }
                    sleep(APART).await;
                }
            }
            // The camera is not signed in to, or it begins anew.
            sleep(LOOK_AGAIN).await;
        }
    })
}

fn said(track: u16, moved: Moved) -> Say {
    Say::Motion {
        track,
        time: stamp::iso(stamp::down(now())),
        on: moved.on,
        value: moved.value,
        cells: moved.cells.map(|cells| base64(&cells)),
    }
}
