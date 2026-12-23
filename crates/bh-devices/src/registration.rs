//! How recording servers join: one asks and is stored as pending, an administrator accepts it
//! once, and from then on it is recognised by the certificate it showed. The rules are those of
//! `bh-model`.

mod actions;
mod rules;
mod steps;

use bh_action::{Catalogue, CatalogueError, Later};
use bh_db::Db;
use bh_http::{Access, Method, Request, Response, Router};
use bh_model::fingerprint::Fingerprint;
use bh_model::registration::RegistrationRequest;
use bh_model::server::Server;

use crate::config::Config;
use crate::with;

pub use steps::{Asked, Change, accept, accepted, ask, decide, remove};

/// Whoever reaches the port may ask, so what nobody has decided about yet has an upper end.
pub const MAX_PENDING: usize = 1000;

/// Adds what a user can do with the servers that asked.
pub fn register(config: &Config, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
    actions::register(config, catalogue)
}

/// Adds the routes of the servers that ask.
pub fn add(config: &Config, router: &mut Router) {
    router
        .route(
            Method::Post,
            "/api/registrations",
            Access::Peer,
            "Asks to join, or says again who is asking, and answers how the registration stands.",
            with(config, post),
        )
        .route(
            Method::Get,
            "/api/registrations/self",
            Access::Peer,
            "Shows the caller its own registration.",
            with(config, show_own),
        )
        .route(
            Method::Get,
            "/api/servers/self",
            Access::Peer,
            "Shows an accepted recording server its registration and refuses every other caller.",
            with(config, show_accepted),
        );
}

/// The database, or the finished 503 that says why there is none right now.
fn database(config: &Config) -> Result<Db, Response> {
    config.db().map_err(|why| Response::from_error(503, why))
}

async fn post(this: Config, request: Request) -> Result<Response, Response> {
    let shown = shown(&request)?;
    let said: RegistrationRequest = request.json()?;
    rules::check_version(said.version()).map_err(|why| Response::from_error(400, why))?;
    let address = rules::seen_address(request.caller().address(), said.address())
        .map_err(|why| Response::from_error(400, why))?;
    let version = said.version().to_owned();
    let wanted = RegistrationRequest::new(said.name().clone(), said.role(), address, version)?;

    // A waiting server asks again and again. While nothing changes, that needs no turn.
    let known = steps::find(&database(&this)?, &shown).await?;
    if let Some(known) = known
        && rules::updated(&known, &wanted) == known
    {
        return Ok(Response::json(&known));
    }

    let changes = this.changes.clone();
    let work = async move { ask(&database(&this)?, &shown, &wanted, MAX_PENDING).await };
    let ended = changes.run(work).await;
    let asked = ended.map_err(|why| Response::from_error(503, why))??;
    Ok(if asked.is_new {
        Response::created(&asked.server)
    } else {
        Response::json(&asked.server)
    })
}

async fn show_own(this: Config, request: Request) -> Result<Response, Response> {
    let shown = shown(&request)?;
    let known = steps::find(&database(&this)?, &shown).await?;
    known
        .map(|known| Response::json(&known))
        .ok_or_else(|| Response::from_error(404, rules::unknown()))
}

async fn show_accepted(this: Config, request: Request) -> Result<Response, Response> {
    let shown = shown(&request)?;
    let server = accepted(&database(&this)?, &shown).await?;
    Ok(Response::json(&server))
}

/// [`accepted`] for the caller of a request.
pub fn admit<'a>(db: &'a Db, request: &'a Request) -> Later<'a, Result<Server, Response>> {
    Box::pin(async move { accepted(db, &shown(request)?).await })
}

/// The certificate the caller proved to own. What the body says about it does not count.
fn shown(request: &Request) -> Result<Fingerprint, Response> {
    // The router lets nobody without one into a `Peer` route.
    request.caller().fingerprint().cloned().ok_or_else(|| {
        Response::error(
            403,
            "http.certificate_needed",
            "This is for other Blickholm servers only: the caller must show its certificate.",
        )
    })
}
