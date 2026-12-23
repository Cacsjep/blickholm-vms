//! The recordings of the cameras on a disk: written, repaired, found, read and deleted. It may
//! use `bh-model`, `bh-media`, `bh-mp4`, `bh-log` and `ring`, and no network or async runtime.
//!
//! A [`Storage`] is one folder on one disk: `<server>/<sensor>/<stream>/<UTC date>/<UTC time>.mp4`
//! and a `day.idx` in each folder of a day. Sound and metadata have files of their own in folders
//! beside that of the video, are written and read the same way, and go together with the video. A [`Writer`] records one stream, a [`Reader`] plays one
//! for one viewer, [`Storage::keep`] deletes, [`Storage::load`] finds what is there after a start
//! and repairs what a crash left open.
//!
//! Every call can wait for the disk. Writers of one disk belong on one thread of their own, which
//! takes frames from a queue with an upper end and calls [`Writer::tick`] each second. A reader is
//! moved into `spawn_blocking` with its request and comes back with the answer. All of them can be
//! sent between threads, and none holds a lock while it reads or writes video.

mod catalogue;
mod clock;
mod day;
mod disk;
mod error;
mod file;
mod keep;
mod motion;
mod place;
mod reader;
mod repair;
mod segment;
mod storage;
#[cfg(test)]
mod testing;
mod timeline;
mod writer;

pub use bh_mp4::{GapReason, Marks, Mp4Error};
pub use disk::Space;
pub use error::ArchiveError;
pub use keep::{Keep, Kept, Locked};
pub use motion::Motion;
pub use place::{PartKind, StreamKey};
pub use reader::{Direction, Found, Reader, Recorded};
pub use storage::{Loaded, Storage};
pub use timeline::{MAX_SPANS, Span, SpanKind};
pub use writer::{Need, Writer};
