//! The first set-up: while the database has no user, whoever reaches the page makes the first
//! administrator. So that this does not stay open unseen, the log warns until it is done.

use std::time::Duration;

use bh_db::{Db, DbError};
use bh_http::{Access, Method, Request, Response};
use bh_model::user::{UserRole, check_password, check_user_name};
use bh_node::{Node, Service};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use crate::database::{Database, query_failed};
use crate::session::{self, Sessions, SignedIn};
use crate::with;

const REMIND_PAUSE: Duration = Duration::from_secs(60 * 60);
/// How soon it is looked again while the database does not answer, as it is right after the start.
const RETRY_PAUSE: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct SetUp {
    database: Database,
    sessions: Sessions,
}

/// The answer of `GET /api/setup` and `GET /local/setup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Needed {
    pub needed: bool,
}

/// The body of `POST /api/setup`; other fields are ignored. It has no `Debug`, because of the
/// password.
#[derive(Deserialize)]
struct FirstUser {
    name: String,
    password: String,
}

pub fn add(node: &Node, database: &Database, sessions: &Sessions, service: &mut Service) {
    let (stop, reminded) = (node.stop().clone(), database.clone());
    service.work("setup", async move {
        tokio::select! {
            biased;
            () = stop.wait() => {}
            () = remind(&reminded) => {}
        }
    });
    let this = SetUp {
        database: database.clone(),
        sessions: sessions.clone(),
    };
    service
        .routes()
        .route(
            Method::Get,
            "/local/setup",
            Access::Local,
            "Says whether the first administrator still has to be created in the page.",
            with(&this, show),
        )
        .route(
            Method::Get,
            "/api/setup",
            Access::Open,
            "Says whether the first set-up is still to be done.",
            with(&this, show),
        )
        .route(
            Method::Post,
            "/api/setup",
            Access::Open,
            "Makes the first administrator and signs them in, while there is no user.",
            with(&this, post),
        );
}

async fn show(this: SetUp, _: Request) -> Result<Response, Response> {
    let needed = is_needed(&this.database.get()?)
        .await
        .map_err(|why| query_failed(&why))?;
    Ok(Response::json(&Needed { needed }))
}

async fn post(this: SetUp, request: Request) -> Result<Response, Response> {
    let wanted: FirstUser = request.json()?;
    let db = this.database.get()?;
    if !is_needed(&db).await.map_err(|why| query_failed(&why))? {
        return Err(not_needed());
    }
    check_user_name(&wanted.name)?;
    check_password(&wanted.password)?;
    let hash = this.sessions.passwords().hash(wanted.password).await?;
    // Of two at the same time the database lets one through.
    let user = db
        .create_first_user(&wanted.name, &hash, UserRole::Administrator)
        .await
        .map_err(|why| query_failed(&why))?
        .ok_or_else(not_needed)?;
    bh_log::info!(
        "The first set-up is done: the administrator {:?} was made from {}.",
        user.name,
        session::place(session::address(request.caller()))
    );

    let signed_in = SignedIn { user };
    let answer = Response::created(&signed_in);
    // The user is there, whatever comes of the session: without one they sign in.
    let opened = session::open(&db, signed_in.user.id, answer.clone()).await;
    Ok(opened.unwrap_or(answer))
}

async fn is_needed(db: &Db) -> Result<bool, DbError> {
    Ok(db.user_count().await? == 0)
}

/// Warns as soon as the database answers and then every hour, while there is no user. It goes on
/// after the set-up, because the database can be exchanged for an empty one.
async fn remind(database: &Database) {
    loop {
        let needed = match database.state() {
            Ok(db) => is_needed(&db).await.ok(),
            Err(_) => None,
        };
        if needed == Some(true) {
            bh_log::warn!(
                "The first administrator is not created yet, and until then anybody who reaches \
                 the web page of this management server can do it: open the page and create the \
                 administrator now."
            );
        }
        // Why the database does not answer is in its health part.
        sleep(needed.map_or(RETRY_PAUSE, |_| REMIND_PAUSE)).await;
    }
}

fn not_needed() -> Response {
    Response::error(
        409,
        "setup.not_needed",
        "The set-up was not done again, because this system already has a user: sign in instead.",
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::{Browser, Running, refused};

    #[tokio::test]
    async fn without_a_database_every_route_says_why() {
        let running = Running::start(None, crate::features).await;
        let mut browser = Browser::new(&running);
        let body = json!({ "name": "admin", "password": "only-for-this-test" });
        let not_set = (503, "database.not_set".to_owned());
        let answer = browser.call("GET", "/api/setup", None).await;
        assert_eq!(answer.refusal(), not_set);
        let answer = browser.call("POST", "/api/setup", Some(&body)).await;
        assert_eq!(answer.refusal(), not_set);
        let answer = browser.call("POST", "/api/setup", Some(&json!({}))).await;
        assert_eq!(answer.refusal(), (400, "http.bad_json".to_owned()));

        let answer = browser.call("GET", "/local/setup", None).await;
        assert_eq!(answer.status, 404);
        let local = running.client.get_json::<Needed>("/local/setup").await;
        let (status, error) = refused(local);
        assert_eq!((status, error.code), not_set);
        running.end().await;
    }
}
