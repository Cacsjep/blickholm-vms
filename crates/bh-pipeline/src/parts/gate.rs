//! Whether sound and metadata may have sessions: after the video, and not while the camera has too
//! few for it.

use std::time::Duration;

use tokio::time::Instant;

use crate::hub::Glance;
use crate::state::Phase;
use crate::wants::earlier;

/// After they were given up they stay closed for so long.
const BARRED: Duration = Duration::from_secs(300);
/// The camera needs a moment until a session that ended is free.
const FREED_AFTER: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Gate {
    is_open: bool,
    barred_until: Option<Instant>,
    retry: Retry,
}

/// The one try of the video with the sessions that were given up.
#[derive(Default, Clone, Copy)]
enum Retry {
    #[default]
    None,
    WhenClosed,
    At(Instant),
}

impl Gate {
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn is_barred(&self) -> bool {
        self.barred_until.is_some()
    }

    /// When to step again although nothing changed.
    pub fn next(&self) -> Option<Instant> {
        let retry = match self.retry {
            Retry::At(at) => Some(at),
            Retry::None | Retry::WhenClosed => None,
        };
        earlier(self.barred_until, retry)
    }

    /// A person asks.
    pub fn unbar(&mut self) {
        self.barred_until = None;
        self.retry = Retry::None;
    }

    /// `are_closed`: no part has a session. Returns whether the video that found none is to try
    /// again now.
    pub fn step(&mut self, now: Instant, videos: &[Glance], are_closed: bool) -> bool {
        if self.barred_until.is_some_and(|until| until <= now) {
            self.barred_until = None;
        }
        if videos.iter().any(|video| video.is_full) {
            if self.is_open && !are_closed {
                self.barred_until = Some(now + BARRED);
                self.retry = Retry::WhenClosed;
            }
            self.is_open = false;
        } else if !self.is_barred() && !videos.iter().any(is_opening) && videos.iter().any(is_there)
        {
            // From now on they stay, also when the video is lost for a while.
            self.is_open = true;
        }
        match self.retry {
            Retry::WhenClosed if are_closed => self.retry = Retry::At(now + FREED_AFTER),
            Retry::At(at) if at <= now => {
                self.retry = Retry::None;
                return true;
            }
            _ => {}
        }
        false
    }
}

fn is_opening(video: &Glance) -> bool {
    match video.phase {
        Phase::Preparing | Phase::Starting => true,
        Phase::Idle => video.is_needed,
        Phase::Ready | Phase::Running | Phase::Waiting | Phase::Unusable => false,
    }
}

fn is_there(video: &Glance) -> bool {
    matches!(video.phase, Phase::Ready | Phase::Running)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(phase: Phase) -> Glance {
        Glance {
            is_needed: true,
            phase,
            is_full: false,
        }
    }

    const FULL: Glance = Glance {
        is_needed: true,
        phase: Phase::Waiting,
        is_full: true,
    };

    #[tokio::test(start_paused = true)]
    async fn it_opens_after_the_video() {
        let mut gate = Gate::default();
        let now = Instant::now();
        for (videos, is_open) in [
            (vec![video(Phase::Idle)], false),
            (vec![video(Phase::Running), video(Phase::Preparing)], false),
            (vec![video(Phase::Waiting)], false),
            (vec![FULL, video(Phase::Running)], false),
            // One that fails for another reason holds up nothing.
            (vec![video(Phase::Waiting), video(Phase::Ready)], true),
            (vec![video(Phase::Preparing)], true),
        ] {
            assert!(!gate.step(now, &videos, true));
            assert_eq!((gate.is_open(), gate.is_barred()), (is_open, false));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn it_gives_way_once_to_video_without_a_session() {
        let mut gate = Gate::default();
        let now = Instant::now();
        let after = |seconds| now + Duration::from_secs(seconds);
        gate.step(now, &[video(Phase::Running)], true);
        let videos = [video(Phase::Running), FULL];
        assert!(!gate.step(now, &videos, false));
        assert!(gate.is_barred() && !gate.is_open());
        assert!(!gate.step(after(1), &videos, true));
        assert_eq!(gate.next(), Some(after(3)));
        assert!(gate.step(after(3), &videos, true));
        // Still full: there is nothing more to give.
        assert!(!gate.step(after(4), &videos, true));
        assert_eq!(gate.next(), Some(after(300)));
        gate.step(after(300), &videos, true);
        assert!(!gate.is_barred() && !gate.is_open());
        gate.step(after(301), &[video(Phase::Running)], true);
        assert!(gate.is_open());
    }
}
