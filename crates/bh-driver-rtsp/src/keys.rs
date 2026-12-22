//! What the parts of a device are called. A stream is known by its path, because nothing else of
//! a camera stays the same. The first video track of a path has the path as its key; every other
//! track has `#` and its place in the description behind it.

use bh_rtsp::{Track, TrackKind};

/// The keys of the tracks at a path, in their order.
pub(crate) fn of<'a>(path: &'a str, tracks: &'a [Track]) -> impl Iterator<Item = String> + 'a {
    let first = tracks
        .iter()
        .position(|track| track.kind == TrackKind::Video);
    (0..tracks.len()).map(move |place| {
        if Some(place) == first {
            path.to_owned()
        } else {
            format!("{path}#{}", place + 1)
        }
    })
}

/// The path in a key.
pub(crate) fn path(key: &str) -> &str {
    key.split('#').next().unwrap_or_default()
}

/// What a person reads. What stands behind `?` may hold a secret and is left out.
pub(crate) fn name(key: &str) -> String {
    let path = path(key);
    path.split('?').next().unwrap_or_default().to_owned()
}
