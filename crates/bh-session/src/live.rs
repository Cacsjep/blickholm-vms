//! Live video of one track: the frames of the pipeline as they come. When the camera is changed
//! or comes back, the track goes on by itself.

use std::time::Duration;

use bh_media::{Flags, Frame, StartPoint, UtcMicros};
use bh_model::error::ApiError;
use tokio::time::sleep;

use super::choice::choose;
use super::message::{Say, unknown_camera};
use super::out::{Ended, Picture};
use super::track::Work;
use super::{Line, Viewer, live_parts, now};

/// Until the camera is looked for again. What it does meanwhile the state says.
pub(super) const LOOK_AGAIN: Duration = Duration::from_millis(300);
/// Frames that waited for longer are left out up to the next start point.
const LATE: i64 = 3_000_000;

pub(super) async fn play(work: &mut Work, req: u32) -> Result<(), Ended> {
    // Other parts may be recorded than there are live, so they are said again after this.
    work.parts_told = None;
    let _parts = live_parts::start(work, req);
    let next = work.next_order();
    tokio::select! {
        biased;
        () = next => Err(Ended::Over),
        done = show(work, req) => done,
    }
}

async fn show(work: &mut Work, req: u32) -> Result<(), Ended> {
    let mut is_told_off = false;
    loop {
        let Some(camera) = work.cameras.camera(&work.sensor) else {
            work.out.error(req, unknown_camera(&work.sensor)).await?;
            let track = work.out.track;
            return work.out.say(Say::End { track, req }).await;
        };
        let is_off = !camera.sensor.is_on || matches!(camera.line, Line::Off);
        if is_off {
            if !is_told_off {
                is_told_off = true;
                work.out
                    .error(req, off(camera.sensor.name.as_str()))
                    .await?;
            }
            sleep(LOOK_AGAIN).await;
            continue;
        }
        is_told_off = false;
        let stream = choose(
            work.wanted,
            work.width,
            &camera.sensor.uses,
            &camera.streams,
        );
        let viewer = stream.and_then(|stream| work.cameras.view(&work.sensor, &stream.id));
        match viewer {
            Some(viewer) => follow(work, req, viewer).await?,
            // The camera is being signed in to, or it could not be.
            None => sleep(LOOK_AGAIN).await,
        }
    }
}

/// Whether it waited for too long to be of use live.
pub(super) fn is_late(frame: &Frame) -> bool {
    now().saturating_sub(frame.arrival().get()) > LATE
}

fn off(name: &str) -> ApiError {
    let sentence =
        format!("There is no video from {name}, because it is switched off: switch it on.");
    ApiError::new("media.camera_off", sentence).with("name", name)
}

/// Until the camera is removed or begins anew.
async fn follow(work: &mut Work, req: u32, mut viewer: Box<dyn Viewer>) -> Result<(), Ended> {
    if let Some(known) = viewer.last_known() {
        let flags = Flags {
            start_point: true,
            last_known_picture: true,
            ..Flags::default()
        };
        send(work, req, &known, flags, (known.arrival(), 0)).await?;
    }
    let mut clock = Clock::default();
    let mut is_behind = false;
    while let Some(viewed) = viewer.next().await {
        let frame = &viewed.frame;
        let time = clock.time(frame);
        if !viewed.is_past && is_late(frame) {
            is_behind = true;
        } else if is_behind && !frame.is_key_frame() {
            continue;
        } else {
            let flags = Flags {
                start_point: frame.start() != StartPoint::No,
                decode_only: viewed.is_past,
                gap_before: viewed.skipped_before || is_behind,
                loss_before: frame.lost_before() > 0,
                ..Flags::default()
            };
            is_behind = false;
            send(work, req, frame, flags, time).await?;
        }
    }
    Ok(())
}

async fn send(
    work: &mut Work,
    request: u32,
    frame: &Frame,
    flags: Flags,
    (time, duration_micros): (UtcMicros, u32),
) -> Result<(), Ended> {
    let picture = Picture {
        request,
        flags,
        time,
        duration_micros,
        config: frame.config(),
        data: frame.payload(),
    };
    work.out.picture(picture).await
}

/// The time a frame is shown at: the distances are those of the stream, which are even, and the
/// time of day is that of the arrival, which is not.
#[derive(Default)]
pub(super) struct Clock {
    /// Arrival and time in the stream of the frame it counts from.
    from: Option<(i64, i64)>,
    last: Option<i64>,
    duration: u32,
}

impl Clock {
    /// The two may differ by so much, as after the clock was set or packets waited.
    const LOOSE: i64 = 500_000;

    /// Time and duration. Of a duration only the distance to the frame before is known.
    pub(super) fn time(&mut self, frame: &Frame) -> (UtcMicros, u32) {
        let arrival = frame.arrival().get();
        let media = i64::try_from(frame.media_time().micros()).unwrap_or(i64::MAX);
        let distance = self.last.map(|last| media.saturating_sub(last));
        self.last = Some(media);
        if let Some(distance) = distance
            && (1..10_000_000).contains(&distance)
        {
            self.duration = u32::try_from(distance).unwrap_or_default();
        }
        let (from, start) = *self.from.get_or_insert((arrival, media));
        let time = from.saturating_add(media.saturating_sub(start));
        let is_near = time.saturating_sub(arrival).abs() <= Self::LOOSE;
        match UtcMicros::new(time) {
            Ok(time) if is_near => (time, self.duration),
            _ => {
                self.from = Some((arrival, media));
                (frame.arrival(), self.duration)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::frame_at;

    #[test]
    fn times_are_even_and_follow_the_clock() {
        let mut clock = Clock::default();
        let start = 1_900_000_000_000_000;
        let mut time = |arrival: i64, number: u32| {
            let (time, duration) = clock.time(&frame_at(start + arrival, number));
            (time.get() - start, duration)
        };
        assert_eq!(time(0, 0), (0, 0));
        // It arrived late, but is shown in its turn.
        assert_eq!(time(70_000, 1), (40_000, 40_000));
        assert_eq!(time(81_000, 2), (80_000, 40_000));
        // The clock was set.
        assert_eq!(time(9_000_000, 3), (9_000_000, 40_000));
        assert_eq!(time(9_045_000, 4), (9_040_000, 40_000));
    }
}
