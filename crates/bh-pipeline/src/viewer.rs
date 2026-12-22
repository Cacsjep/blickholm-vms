//! A viewer of a stream: gets every frame, or skips to a key frame when it is too slow.

use std::sync::Arc;

use bh_media::Frame;
use tokio::sync::mpsc;

use crate::hub::Hub;

/// Frames waiting for one viewer: the group it joins with, and some more.
const QUEUE: usize = 160;

#[derive(Debug, Clone)]
pub struct Viewed {
    pub frame: Arc<Frame>,
    /// Frames before it were left out.
    pub skipped_before: bool,
    /// It is from before the viewer joined and only needed to decode what follows.
    pub is_past: bool,
}

/// The end of the hub.
pub(crate) struct Seat {
    pub number: u64,
    frames: mpsc::Sender<Viewed>,
    /// Nothing until the next start point; with `true` something was left out.
    waits: Option<bool>,
}

impl Seat {
    /// One that begins with the next start point.
    pub fn new(number: u64) -> (Self, mpsc::Receiver<Viewed>) {
        let (frames, received) = mpsc::channel(QUEUE);
        let seat = Self {
            number,
            frames,
            waits: Some(false),
        };
        (seat, received)
    }

    /// Never waits: a full queue costs this viewer what follows up to a start point.
    pub fn give(&mut self, frame: &Arc<Frame>, is_past: bool) {
        if self.waits.is_some() && !frame.is_key_frame() {
            return;
        }
        let viewed = Viewed {
            frame: frame.clone(),
            skipped_before: self.waits.unwrap_or(false),
            is_past,
        };
        self.waits = self.frames.try_send(viewed).is_err().then_some(true);
    }

    /// The stream ended or was paused.
    pub fn interrupted(&mut self) {
        self.waits = Some(true);
    }
}

/// Dropping it ends the need for the stream.
pub struct Viewer {
    pub(crate) frames: mpsc::Receiver<Viewed>,
    pub(crate) hub: Arc<Hub>,
    pub(crate) number: u64,
    pub(crate) last_known: Option<Arc<Frame>>,
}

impl Viewer {
    /// The next frame, first a key frame. `None`: the stream was removed.
    pub async fn next(&mut self) -> Option<Viewed> {
        self.frames.recv().await
    }

    /// The last key frame from before this viewer came, when the stream did not run then: to be
    /// shown with its age until a frame comes.
    pub fn last_known(&self) -> Option<&Arc<Frame>> {
        self.last_known.as_ref()
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.hub.leave(self.number);
    }
}
