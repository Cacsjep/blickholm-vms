//! Video and what was recorded, for the management server, which passes it on to signed-in
//! people: the media connection (`session`, with `live` and `archive` behind it), sound and
//! metadata beside the video (`beside`, with `live_parts` and `strip`), what moves now (`moves`),
//! the timeline and the state of a camera. It may use the crates below it, `serde`, `serde_json`
//! and `tokio`.
//! It knows neither the pipeline nor a driver: what it needs of them are the traits of `source`,
//! which the recording server fulfils.
//!
//! `docs\architecture\recording.md` 8 describes the messages; their forms are in `message`. A
//! person who comes to this server directly, with a signed ticket, comes later. The one place for
//! that is `session::greet`, which now takes the word of the management server.

mod archive;
mod beside;
mod choice;
mod codec;
mod figures;
mod live;
mod live_parts;
mod message;
mod moves;
mod out;
mod session;
mod shelf;
mod source;
mod stamp;
mod state;
mod strip;
mod task;
#[cfg(test)]
mod testing;
mod timeline;
mod track;

use std::sync::Arc;
use std::time::Duration;

use bh_http::ws::Limits;
use bh_http::{Access, Method, Request, Response, Router};
use bh_media::UtcMicros;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::SensorId;
use bh_service::Stop;

pub use source::{
    Belonging, Camera, Cameras, DetectedBy, Line, Motion, MotionViewer, Moved, Needed, OpenStorage,
    Phase, Recording, Running, RunningStream, Upcoming, Viewed, Viewer, now,
};
pub use task::Task;

/// Frames that wait for a slow line are old, so few may.
const LIMITS: Limits = Limits {
    message: 64 * 1024,
    queue: 4 * 1024 * 1024,
    idle: Duration::from_secs(20),
};

#[derive(Clone)]
struct Media {
    stop: Stop,
    belonging: Arc<dyn Belonging>,
    cameras: Arc<dyn Cameras>,
    /// What was read of the disk for the states.
    remembered: Arc<figures::Remembered>,
}

/// Adds the routes. `stop` ends the connections.
pub fn add(
    router: &mut Router,
    stop: &Stop,
    belonging: Arc<dyn Belonging>,
    cameras: Arc<dyn Cameras>,
) {
    let this = Media {
        stop: stop.clone(),
        belonging,
        cameras,
        remembered: Arc::default(),
    };
    let (for_session, for_timeline, for_state) = (this.clone(), this.clone(), this);
    router
        .websocket(
            "/api/media/session",
            Access::Peer,
            "Opens the media connection: live video and recordings.",
            LIMITS,
            move |request, socket| session::serve(for_session.clone(), request, socket),
        )
        .route(
            Method::Get,
            "/api/media/timeline",
            Access::Peer,
            "Shows what was recorded of a camera between two times, with motion and gaps.",
            move |request| timeline_of(for_timeline.clone(), request),
        )
        .route(
            Method::Get,
            "/api/media/state",
            Access::Peer,
            "Shows what the streams of a camera do now, and how full the storages are.",
            move |request| state_of(for_state.clone(), request),
        );
}

impl Media {
    fn is_let_in(&self, shown: Option<&Fingerprint>) -> bool {
        shown.is_some_and(|shown| self.belonging.is_ours(shown))
    }

    /// The camera in the query of the management server.
    fn asked(&self, request: &Request) -> Result<SensorId, Response> {
        if !self.is_let_in(request.caller().fingerprint()) {
            return Err(Response::from_error(403, message::not_ours()));
        }
        SensorId::parse(request.query("sensor").unwrap_or_default())
            .map_err(|broken| Response::from_error(400, broken.api_error()))
    }
}

async fn timeline_of(this: Media, request: Request) -> Result<Response, Response> {
    let sensor = this.asked(&request)?;
    let (from, to) = (time(&request, "from")?, time(&request, "to")?);
    if from >= to {
        let why = "Nothing was looked up, because the end is not after the beginning: choose a \
                   later end.";
        return Err(Response::error(400, "archive.span_empty", why));
    }
    let row = timeline::of_camera(&this.cameras, &sensor, from, to).await;
    row.map(|row| Response::json(&row))
        .map_err(|why| Response::from_error(500, why))
}

fn time(request: &Request, name: &str) -> Result<UtcMicros, Response> {
    let text = request.query(name).unwrap_or_default();
    stamp::read(text).map_err(|why| Response::from_error(400, why))
}

async fn state_of(this: Media, request: Request) -> Result<Response, Response> {
    let sensor = this.asked(&request)?;
    match state::whole(&this.cameras, &sensor, &this.remembered).await {
        Some(state) => Ok(Response::json(&state)),
        None => Err(Response::from_error(404, message::unknown_camera(&sensor))),
    }
}

#[cfg(test)]
mod tests;
