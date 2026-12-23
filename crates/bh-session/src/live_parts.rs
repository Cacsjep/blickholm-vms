//! Live sound and metadata of one track, beside its video and never in its way: what does not fit
//! through the line now is left out and counted.

use std::sync::Arc;
use std::time::Duration;

use bh_archive::PartKind;
use bh_media::Flags;
use bh_model::id::SensorId;
use tokio::time::sleep;

use super::beside::{Beside, Part, live_parts};
use super::live::{Clock, LOOK_AGAIN, is_late};
use super::message::Say;
use super::out::{Ended, Out, Picture};
use super::track::Work;
use super::{Cameras, Task, Viewed, Viewer};

/// How often is looked whether the camera has other parts now.
const LOOK: Duration = Duration::from_secs(1);

struct Side {
    cameras: Arc<dyn Cameras>,
    sensor: SensorId,
    beside: Arc<Beside>,
    req: u32,
}

/// It ends when the task is dropped.
pub(super) fn start(work: &Work, req: u32) -> Task {
    let side = Side {
        cameras: work.cameras.clone(),
        sensor: work.sensor.clone(),
        beside: work.beside.clone(),
        req,
    };
    let to_tell = work.out.beside(PartKind::Sound);
    let sound = work.out.beside(PartKind::Sound);
    let metadata = work.out.beside(PartKind::Metadata);
    Task::spawn(async move {
        tokio::join!(
            side.tell(&to_tell),
            side.run(PartKind::Sound, sound),
            side.run(PartKind::Metadata, metadata),
        );
    })
}

impl Side {
    /// Says which parts there are, and again when they are others.
    async fn tell(&self, out: &Out) {
        let mut told: Option<Vec<Part>> = None;
        loop {
            let now: Option<Vec<Part>> = match live_parts(&self.cameras, &self.sensor) {
                Some(parts) => {
                    let part = |(kind, stream)| Part::new(kind, Some(&stream));
                    Some(parts.into_iter().map(part).collect())
                }
                // While the camera is away for a moment, what was said stays.
                None => told.is_none().then(Vec::new),
            };
            if let Some(parts) = now.filter(|now| told.as_ref() != Some(now)) {
                told = Some(parts.clone());
                let track = out.track;
                if out.say(Say::Parts { track, parts }).await.is_err() {
                    return;
                }
            }
            sleep(LOOK).await;
        }
    }

    async fn run(&self, kind: PartKind, mut out: Out) {
        loop {
            self.beside.until(kind, true).await;
            let ended = tokio::select! {
                biased;
                () = self.beside.until(kind, false) => continue,
                ended = self.follow(kind, &mut out) => ended,
            };
            let Ended::Failed(why) = ended else {
                return;
            };
            bh_log::warn!("{}", why.error);
            if out.error(self.req, why).await.is_err() {
                return;
            }
            // Switching it on again tries it again.
            self.beside.until(kind, false).await;
        }
    }

    /// Goes on by itself when the camera comes back or gives the part from now on.
    async fn follow(&self, kind: PartKind, out: &mut Out) -> Ended {
        loop {
            if let Some(mut viewer) = self.viewer(kind) {
                let mut clock = Clock::default();
                let mut is_behind = false;
                while let Some(viewed) = viewer.next().await {
                    if let Err(ended) = self.give(kind, out, &viewed, &mut clock, &mut is_behind) {
                        return ended;
                    }
                }
            }
            sleep(LOOK_AGAIN).await;
        }
    }

    fn viewer(&self, kind: PartKind) -> Option<Box<dyn Viewer>> {
        let parts = live_parts(&self.cameras, &self.sensor)?;
        let (_, stream) = parts.into_iter().find(|(one, _)| *one == kind)?;
        self.cameras.view(&self.sensor, &stream.id)
    }

    fn give(
        &self,
        kind: PartKind,
        out: &mut Out,
        viewed: &Viewed,
        clock: &mut Clock,
        is_behind: &mut bool,
    ) -> Result<(), Ended> {
        let frame = &viewed.frame;
        let (time, duration_micros) = match kind {
            // Sound of before is over, while the last document still says how things are.
            PartKind::Sound if viewed.is_past => return Ok(()),
            PartKind::Sound => clock.time(frame),
            // Its own time says nothing.
            PartKind::Metadata => (frame.arrival(), 0),
        };
        let flags = Flags {
            start_point: true,
            last_known_picture: viewed.is_past,
            gap_before: viewed.skipped_before || *is_behind,
            loss_before: frame.lost_before() > 0,
            ..Flags::default()
        };
        let picture = Picture {
            request: self.req,
            flags,
            time,
            duration_micros,
            config: frame.config(),
            data: frame.payload(),
        };
        let is_old = !viewed.is_past && is_late(frame);
        *is_behind = is_old || !out.offer(&picture)?;
        if *is_behind {
            self.beside.drop_one(kind);
        }
        Ok(())
    }
}
