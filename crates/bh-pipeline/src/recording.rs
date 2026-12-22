//! What the hub knows of the recording of its stream: what is on the disk and what the writer was
//! told.

use std::sync::Arc;

use bh_archive::{GapReason, Marks};

use crate::buffer::Held;
use crate::disk::{Disk, Recorder};

/// Where a stream is recorded.
pub(crate) struct Recording {
    pub recorder: Arc<Recorder>,
    pub disk: Arc<Disk>,
    pub storage: String,
    pub days: Option<u16>,
    pub is_on: bool,
    /// The first frame that is not on the disk.
    pub next: u64,
    /// The writer knows that something is missing before the next frame.
    pub is_paused: bool,
    /// The disk had too much to do: nothing up to the next start point.
    pub skips: bool,
}

impl Recording {
    pub fn pause(&mut self, reason: GapReason) {
        if !self.is_paused {
            self.is_paused = true;
            self.disk.pause(&self.recorder, reason);
        }
    }

    pub fn give(&mut self, held: &Held) {
        if self.skips && !held.frame.is_key_frame() {
            return;
        }
        let marks = Marks {
            days: self.days,
            motion: held.motion,
            event: false,
            motion_level: held.level,
        };
        self.skips = !self.disk.frame(&self.recorder, &held.frame, marks);
        if self.skips {
            self.pause(GapReason::DiskFailed);
        } else {
            self.is_paused = false;
            self.next = held.number.saturating_add(1);
        }
    }
}

/// What a recording needs to begin.
pub(crate) struct Begin {
    pub disk: Arc<Disk>,
    pub storage: String,
    pub days: Option<u16>,
    /// The first moment that is wanted, by the arrival of the frames.
    pub from: i64,
}
