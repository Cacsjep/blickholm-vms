//! The steps of a registration against the database: read, ask the rules, write, say so in the
//! log. [`ask`], [`accept`], [`decide`] and [`remove`] must not run at the same time as each other;
//! whoever calls them here sees to that with the queue.

use bh_db::Db;
use bh_http::Response;
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::{ServerId, SiteId};
use bh_model::registration::RegistrationRequest;
use bh_model::server::{Decision, Server};

use super::rules;
use crate::database::{query_error, query_failed};

/// What came of asking to join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub server: Server,
    /// Whether the server was not known before.
    pub is_new: bool,
}

/// A server before and after what was done to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub before: Server,
    pub after: Server,
}

pub(super) async fn all(db: &Db) -> Result<Vec<Server>, Response> {
    db.servers().await.map_err(|why| query_failed(&why))
}

pub(super) async fn find(db: &Db, shown: &Fingerprint) -> Result<Option<Server>, Response> {
    db.server_by_fingerprint(shown)
        .await
        .map_err(|why| query_failed(&why))
}

/// The caller when it is an accepted recording server, or the finished 403. Every
/// route that is only for the servers of the system begins with it.
pub async fn accepted(db: &Db, shown: &Fingerprint) -> Result<Server, Response> {
    let known = find(db, shown).await?;
    rules::admit(known, shown).map_err(|why| Response::from_error(403, why))
}

/// Stores a server that is not known, as long as fewer than `limit` are pending, or takes over
/// what a known one says about itself now.
pub async fn ask(
    db: &Db,
    shown: &Fingerprint,
    request: &RegistrationRequest,
    limit: usize,
) -> Result<Asked, Response> {
    if let Some(known) = find(db, shown).await? {
        let now = rules::updated(&known, request);
        if now != known {
            db.save_server(&now)
                .await
                .map_err(|why| query_failed(&why))?;
            bh_log::info!(
                "The recording server {} ({}) changed what it says about itself.",
                now.name.as_str(),
                now.id.as_str()
            );
        }
        return Ok(Asked {
            server: now,
            is_new: false,
        });
    }
    if rules::count_pending(&all(db).await?) >= limit {
        return Err(Response::from_error(429, rules::too_many(limit)));
    }
    let id = db.new_server_id().await.map_err(|why| query_failed(&why))?;
    let new = rules::created(id, shown, request);
    db.save_server(&new)
        .await
        .map_err(|why| query_failed(&why))?;
    bh_log::info!(
        "The recording server {} ({}) asked to join and waits to be accepted.",
        new.name.as_str(),
        new.id.as_str()
    );
    Ok(Asked {
        server: new,
        is_new: true,
    })
}

/// Accepts a server into this site, or into the only one when none is named. For `trial` see
/// [`decide`].
pub async fn accept(
    db: &Db,
    id: &ServerId,
    site: Option<SiteId>,
    by: &str,
    trial: bool,
) -> Result<Change, ApiError> {
    let sites = db.sites().await.map_err(|why| query_error(&why))?;
    let site = rules::site_for(&sites, site)?;
    decide(db, id, Decision::Accept { site }, by, trial).await
}

/// Accepts or refuses. `by` is the name of the user who does it, for the log. A `trial` changes
/// nothing and answers what the same call without it would.
pub async fn decide(
    db: &Db,
    id: &ServerId,
    decision: Decision,
    by: &str,
    trial: bool,
) -> Result<Change, ApiError> {
    let before = by_id(db, id).await?;
    let after = before
        .decided(decision)
        .map_err(|broken| broken.api_error())?;
    if !trial {
        db.save_server(&after)
            .await
            .map_err(|why| query_error(&why))?;
        bh_log::info!(
            "The user {by:?} changed the recording server {} ({}) from {} to {}.",
            after.name.as_str(),
            id.as_str(),
            rules::state_text(before.state),
            rules::state_text(after.state)
        );
    }
    Ok(Change { before, after })
}

/// Forgets a server and gives back what it was. `by` is the name of the user who does it, for
/// the log. A `trial` forgets nothing.
pub async fn remove(db: &Db, id: &ServerId, by: &str, trial: bool) -> Result<Server, ApiError> {
    let server = by_id(db, id).await?;
    if !trial {
        db.remove_server(id)
            .await
            .map_err(|why| query_error(&why))?;
        bh_log::info!(
            "The user {by:?} removed the recording server {} ({}), which was {}.",
            server.name.as_str(),
            id.as_str(),
            rules::state_text(server.state)
        );
    }
    Ok(server)
}

async fn by_id(db: &Db, id: &ServerId) -> Result<Server, ApiError> {
    db.server(id)
        .await
        .map_err(|why| query_error(&why))?
        .ok_or_else(|| rules::not_found(id))
}
