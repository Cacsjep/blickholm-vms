//! The steps of a registration against the database: read, ask the rules, write, say so in the
//! log. [`ask`], [`decide`] and [`remove`] must not run at the same time as each other; the routes
//! see to that with their queue.

use bh_db::Db;
use bh_http::Response;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::ServerId;
use bh_model::registration::{Decision, Registration, RegistrationRequest, next_state};

use super::rules;
use crate::database::query_failed;

/// What came of asking to join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub registration: Registration,
    /// Whether the server was not known before.
    pub is_new: bool,
}

pub(super) async fn all(db: &Db) -> Result<Vec<Registration>, Response> {
    db.registrations().await.map_err(|why| query_failed(&why))
}

pub(super) async fn find(db: &Db, shown: &Fingerprint) -> Result<Option<Registration>, Response> {
    db.registration_by_fingerprint(shown)
        .await
        .map_err(|why| query_failed(&why))
}

/// The registration of a caller that is an accepted recording server, or the finished 403. Every
/// route that is only for the servers of the system begins with it.
pub async fn accepted(db: &Db, shown: &Fingerprint) -> Result<Registration, Response> {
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
            save(db, &now).await?;
            bh_log::info!(
                "The recording server {} ({}) changed what it says about itself.",
                now.name.as_str(),
                now.id.as_str()
            );
        }
        return Ok(Asked {
            registration: now,
            is_new: false,
        });
    }
    if rules::count_pending(&all(db).await?) >= limit {
        return Err(Response::from_error(429, rules::too_many(limit)));
    }
    let id = db.new_server_id().await.map_err(|why| query_failed(&why))?;
    let new = rules::created(id, shown, request);
    save(db, &new).await?;
    bh_log::info!(
        "The recording server {} ({}) asked to join and waits to be accepted.",
        new.name.as_str(),
        new.id.as_str()
    );
    Ok(Asked {
        registration: new,
        is_new: true,
    })
}

/// Accepts or refuses. `by` is the name of the user who does it, for the log.
pub async fn decide(
    db: &Db,
    id: &ServerId,
    decision: Decision,
    by: &str,
) -> Result<Registration, Response> {
    let mut registration = by_id(db, id).await?;
    let before = registration.state;
    registration.state = next_state(before, decision)
        .map_err(|broken| Response::from_error(409, broken.api_error()))?;
    save(db, &registration).await?;
    bh_log::info!(
        "The user {by:?} changed the recording server {} ({}) from {} to {}.",
        registration.name.as_str(),
        id.as_str(),
        rules::state_text(before),
        rules::state_text(registration.state)
    );
    Ok(registration)
}

/// Forgets a server. `by` is the name of the user who does it, for the log.
pub async fn remove(db: &Db, id: &ServerId, by: &str) -> Result<(), Response> {
    let registration = by_id(db, id).await?;
    db.remove_registration(id)
        .await
        .map_err(|why| query_failed(&why))?;
    bh_log::info!(
        "The user {by:?} removed the recording server {} ({}), which was {}.",
        registration.name.as_str(),
        id.as_str(),
        rules::state_text(registration.state)
    );
    Ok(())
}

async fn by_id(db: &Db, id: &ServerId) -> Result<Registration, Response> {
    db.registration(id)
        .await
        .map_err(|why| query_failed(&why))?
        .ok_or_else(|| Response::from_error(404, rules::not_found(id)))
}

async fn save(db: &Db, registration: &Registration) -> Result<(), Response> {
    db.save_registration(registration)
        .await
        .map_err(|why| query_failed(&why))
}
