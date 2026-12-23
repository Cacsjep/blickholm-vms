//! Video for the page through this server, until a browser can reach a recording server directly.
//! What passes is not read: requests and frames are a matter between the page and the recording
//! server (`docs\architecture\recording.md` 8).

use std::time::Duration;

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_devices::Config;
use bh_http::ws::{Limits, Message, WebSocket, join};
use bh_http::{Access, Request, SESSION_COOKIE};
use bh_model::access::{Right, may};
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::error::ApiError;
use bh_model::registration::RegistrationState;
use bh_model::server::Server;
use bh_model::user::User;
use bh_node::{Node, Service};
use bh_tls::Trust;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use tokio::time::sleep;

use crate::database::query_error;
use crate::session::Sessions;
use crate::with;

const SESSION: &str = "/api/media/session";
/// A key frame of a camera with many pixels is a few megabytes.
const LIMITS: Limits = Limits {
    message: 16 * 1024 * 1024,
    queue: 32 * 1024 * 1024,
    idle: Duration::from_secs(20),
};
/// How soon somebody who signed out or lost the right sees nothing any more.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// The close code when the service itself refuses. The reason is the code of the error.
const REFUSED: u16 = 4000;

const TIME: Type = Type::Whole {
    least: 0,
    most: 253_402_300_799_999,
    step: 1,
    unit: "ms",
};

pub const TIMELINE: Action = Action {
    name: "archive.timeline",
    sentence: "Shows what was recorded of a camera in a span of time.",
    inputs: &[
        Input::needed(
            "from",
            TIME,
            "The beginning, in milliseconds since 1970, UTC.",
        ),
        Input::needed("to", TIME, "The end, in milliseconds since 1970, UTC."),
    ],
    gives: Gives::Value,
    right: Right::See,
    target: Target::Many(Kind::Sensor),
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const STATE: Action = Action {
    name: "stream.state",
    sentence: "Shows what the streams of a camera do now, and whether it is recorded.",
    inputs: &[],
    gives: Gives::Value,
    right: Right::See,
    target: Target::Many(Kind::Sensor),
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

#[derive(Clone)]
struct Media {
    node: Node,
    config: Config,
    sessions: Sessions,
}

#[derive(Deserialize)]
struct Span {
    from: u64,
    to: u64,
}

pub(crate) fn add(node: &Node, config: &Config, sessions: &Sessions, service: &mut Service) {
    let this = Media {
        node: node.clone(),
        config: config.clone(),
        sessions: sessions.clone(),
    };
    service.routes().websocket(
        SESSION,
        Access::User,
        "Opens the media connection to the recording server in the query, for live video and \
         recordings.",
        LIMITS,
        move |request, socket| relay(this.clone(), request, socket),
    );
}

pub(crate) fn register(
    node: &Node,
    config: &Config,
    catalogue: &mut Catalogue,
) -> Result<(), CatalogueError> {
    let this = (node.clone(), config.clone());
    catalogue.register(TIMELINE, with(&this, timeline))?;
    catalogue.register(STATE, with(&this, state))
}

async fn relay(this: Media, request: Request, page: WebSocket) {
    let opened = match open(&this, &request).await {
        Ok(opened) => opened,
        Err(why) => {
            let said = Message::Text(json!({ "error": why }).to_string());
            // Whether it still arrives does not matter.
            let _ = page.send(said).await;
            page.close(REFUSED, &why.code).await;
            return;
        }
    };
    let ending = page.sender();
    let watch = async {
        loop {
            sleep(LOOK_AGAIN).await;
            if let Some(code) = lost(&this, &request).await {
                ending.close(REFUSED, code);
                // The other half is closed by `join`.
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        ended = join(page, opened) => bh_log::debug!("A media connection ended: {ended:?}"),
        () = watch => {}
    }
}

/// The half to the recording server, which is told who watches: it knows this server and trusts
/// it to have checked the right.
async fn open(this: &Media, request: &Request) -> Result<WebSocket, ApiError> {
    let user = request.user().ok_or_else(not_visible)?;
    let server = watched(&this.config, user, request).await?;
    let (address, trust) = reach(&server)?;
    let client = this.node.client();
    let opened = client.websocket(address, SESSION, &trust, LIMITS).await;
    let (socket, _) = opened.map_err(|why| why.api_error())?;
    let hello = json!({ "do": "hello", "user": { "id": user.id, "name": user.name } });
    let said = socket.send(Message::Text(hello.to_string())).await;
    said.map_err(|_| {
        ApiError::new(
            "media.closed",
            "The recording server closed the connection at once: look into its log.",
        )
    })?;
    Ok(socket)
}

/// The server in the query, when this user may see it. With the direct way this is where the
/// ticket is checked and renewed.
async fn watched(config: &Config, user: &User, request: &Request) -> Result<Server, ApiError> {
    let id = request.query("server").unwrap_or_default();
    let world = config.world().await?;
    let held = config.db()?.held_by(&user.id).await;
    let held = held.map_err(|why| query_error(&why))?;
    let server = world.server(&id.to_ascii_lowercase());
    let server = server.filter(|server| may(&held, Right::See, &world.line(server)));
    server.cloned().ok_or_else(not_visible)
}

/// Why this connection must end, if it must. That the database is away is no reason.
async fn lost(this: &Media, request: &Request) -> Option<&'static str> {
    let token = request.cookie(SESSION_COOKIE).unwrap_or_default();
    if this.sessions.is_over(token).await {
        return Some("session.none");
    }
    let user = request.user()?;
    let seen = watched(&this.config, user, request).await;
    let is_accepted = seen.map(|server| reach(&server).is_ok());
    match is_accepted {
        Ok(true) => None,
        Ok(false) => Some("media.not_accepted"),
        Err(why) => (why.code == "media.not_visible").then_some("media.not_visible"),
    }
}

pub(crate) fn reach(server: &Server) -> Result<(&str, Trust), ApiError> {
    if server.state != RegistrationState::Accepted {
        return Err(ApiError::new(
            "media.not_accepted",
            "There is no video from this recording server, because it does not belong to the \
             system: accept it first.",
        ));
    }
    Ok((&server.address, Trust::Pinned(server.fingerprint.clone())))
}

pub(crate) fn not_visible() -> ApiError {
    ApiError::new(
        "media.not_visible",
        "There is no such recording server, or you may not see it: load the page again.",
    )
}

async fn timeline(this: (Node, Config), order: Order<Span>) -> Result<Done, ApiError> {
    let Span { from, to } = *order.inputs;
    if from >= to {
        return Err(ApiError::new(
            "archive.span_empty",
            "Nothing was looked up, because the end is not after the beginning: choose a later \
             end.",
        ));
    }
    let sensor = order.target.unwrap_or_default();
    let query = format!("/api/media/timeline?sensor={sensor}&from={from}&to={to}");
    pass(&this, &sensor, &query).await
}

async fn state(this: (Node, Config), order: Order<NoInputs>) -> Result<Done, ApiError> {
    let sensor = order.target.unwrap_or_default();
    pass(&this, &sensor, &format!("/api/media/state?sensor={sensor}")).await
}

/// The answer of the recording server that has this camera, as it is.
async fn pass((node, config): &(Node, Config), sensor: &str, path: &str) -> Result<Done, ApiError> {
    let world = config.world().await?;
    let home = world.home(Kind::Sensor, sensor);
    let (server, _) = home.ok_or_else(not_visible)?;
    let (address, trust) = reach(server)?;
    let answer = node.client().get_json::<Json>(address, path, &trust).await;
    Done::giving(&answer.map_err(|why| why.api_error())?.0)
}
