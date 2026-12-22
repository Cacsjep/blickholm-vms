//! From the driver to the disk: each stream of a camera is fetched once and shared by its viewers
//! and its recording. It may use `bh-archive`, `bh-driver`, `bh-media`, `bh-model`, `bh-log` and
//! the runtime, and no driver crate, network or database.
//!
//! A [`Pipeline`] holds the storages and cameras of a recording server. Each stream has a hub,
//! which holds the last frames in memory, and a task, which holds the driver's session: ready
//! while nobody needs the stream, running while a rule, a viewer or the search for motion does.
//! Each camera has a task that asks the rules what is to be recorded. Each storage has a thread
//! that writes.
//!
//! Motion is, for now, activity in the stream: guessed from the size of the encoded frames. No
//! picture is looked at.

mod activity;
mod again;
mod buffer;
mod camera;
mod disk;
mod hub;
mod motion;
mod pipeline;
mod recording;
mod runner;
mod state;
mod storages;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod viewer;

pub use camera::{CameraSetup, StreamSetup, Uses};
pub use motion::{Motion, MotionEvent, Sensitivity};
pub use pipeline::{MotionWatch, Pipeline, PipelineError};
pub use state::{CameraState, Counts, NeededBy, Phase, RecordingState, StreamState};
pub use viewer::{Viewed, Viewer};
