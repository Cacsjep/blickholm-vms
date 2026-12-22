//! Signing in and out. A session is a random token in a cookie; the database keeps its hash. The
//! router asks here who the user of a cookie is.

mod failures;

use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bh_db::Db;
use bh_http::{Access, Caller, Method, Request, Response, SESSION_COOKIE};
use bh_model::access::{Held, Right, may};
use bh_model::error::ApiError;
use bh_model::id::UserId;
use bh_model::user::{User, check_user_name};
use bh_node::{Node, Service};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use crate::database::{Database, query_failed};
use crate::password::{Passwords, auth_failed};
use crate::with;
use failures::{Failures, Key};

pub use failures::Limits;

/// How long a session lasts without a request. The cookie lasts as long, counted from the sign-in
/// or from the last time the page asked who is signed in.
const VALID_SECONDS: u32 = 12 * 60 * 60;
/// Longer than any token of ours. A stranger chooses what is in the cookie.
const MAX_TOKEN: usize = 256;
const CLEAN_PAUSE: Duration = Duration::from_secs(60 * 60);

/// Clones are the same one.
#[derive(Clone)]
pub struct Sessions {
    database: Database,
    passwords: Passwords,
    failures: Arc<Mutex<Failures>>,
    /// The code of the last reason why nobody could be recognised, so that it is logged once.
    trouble: Arc<Mutex<Option<String>>>,
}

/// The body of `POST /api/session`. It has no `Debug`, because of the password.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignIn {
    name: String,
    password: String,
}

/// The answer that says who is signed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedIn {
    pub user: UserView,
}

/// The user and what they may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserView {
    pub id: UserId,
    pub name: String,
    /// What they may do in the whole installation. A right they hold on some sites only is not
    /// in it.
    pub rights: Vec<Right>,
}

pub fn add(node: &Node, database: &Database, limits: Limits, service: &mut Service) -> Sessions {
    let this = Sessions {
        database: database.clone(),
        passwords: Passwords::new(),
        failures: Arc::new(Mutex::new(Failures::new(limits))),
        trouble: Arc::default(),
    };
    let (stop, cleaned) = (node.stop().clone(), database.clone());
    service.work("sessions", async move {
        tokio::select! {
            biased;
            () = stop.wait() => {}
            () = clean(&cleaned) => {}
        }
    });
    let router = service.routes();
    let known = this.clone();
    router.authenticator(move |token: String| {
        let known = known.clone();
        async move { known.user(&token).await }
    });
    router
        .route(
            Method::Post,
            "/api/session",
            Access::Open,
            "Signs a user in with name and password and sets the session cookie.",
            with(&this, post),
        )
        .route(
            Method::Get,
            "/api/session",
            Access::Open,
            "Says who is signed in and renews the session cookie.",
            with(&this, show),
        )
        .route(
            Method::Delete,
            "/api/session",
            Access::User,
            "Signs the user out and ends the session.",
            with(&this, delete),
        );
    this
}

async fn post(this: Sessions, request: Request) -> Result<Response, Response> {
    let SignIn { name, password } = request.json()?;
    let db = this.database.get()?;
    let from = address(request.caller());
    let (by_name, by_address) = (Key::name(&name), Key::address(from));
    let keys = [by_name.clone(), by_address.clone()];
    this.failures()
        .begin(&keys, Instant::now())
        .map_err(too_many)?;

    let checked = this.check(&db, &name, password).await;
    let now = Instant::now();
    let user = match checked {
        Ok(Some(user)) => user,
        Ok(None) => {
            this.failures().failed(&keys, now);
            bh_log::warn!(
                "A sign-in as {:?} from {} failed: wrong name or password.",
                start(&name),
                place(from)
            );
            return Err(wrong_login());
        }
        Err(refusal) => {
            for key in &keys {
                this.failures().take_back(key, now);
            }
            return Err(refusal);
        }
    };
    {
        let mut failures = this.failures();
        failures.forget(&by_name);
        // Not forgotten: with one password of their own somebody could go on guessing others.
        failures.take_back(&by_address, now);
    }

    let signed_in = signed_in(&db, user).await?;
    let answer = Response::json(&signed_in);
    let answer = open(&db, &signed_in.user.id, answer).await?;
    bh_log::info!(
        "The user {:?} signed in from {}.",
        signed_in.user.name,
        place(from)
    );
    Ok(answer)
}

async fn show(this: Sessions, request: Request) -> Result<Response, Response> {
    // The router has asked the authenticator already.
    let user = user(&request)?.clone();
    let answer = Response::json(&signed_in(&this.database.get()?, user).await?);
    // The database renews a session in use, so the browser has to keep its cookie as long.
    Ok(match request.cookie(SESSION_COOKIE) {
        Some(token) => answer.with_cookie(SESSION_COOKIE, token, VALID_SECONDS),
        None => answer,
    })
}

async fn delete(this: Sessions, request: Request) -> Result<Response, Response> {
    if let Some(token) = request.cookie(SESSION_COOKIE) {
        let db = this.database.get()?;
        db.end_session(&bh_auth::token_hash(token))
            .await
            .map_err(|why| query_failed(&why))?;
    }
    bh_log::info!("The user {:?} signed out.", user(&request)?.name);
    Ok(Response::empty().without_cookie(SESSION_COOKIE))
}

/// The user who sent the request. The router lets nobody else into a `User` route.
pub(crate) fn user(request: &Request) -> Result<&User, Response> {
    request.user().ok_or_else(nobody)
}

/// The user with the rights that their groups give them.
pub(crate) async fn signed_in(db: &Db, user: User) -> Result<SignedIn, Response> {
    let held = db
        .held_by(&user.id)
        .await
        .map_err(|why| query_failed(&why))?;
    Ok(SignedIn {
        user: UserView {
            id: user.id,
            name: user.name,
            rights: rights_everywhere(&held),
        },
    })
}

fn rights_everywhere(held: &[Held]) -> Vec<Right> {
    // Only a grant on the whole installation reaches what lies in no site.
    let is_held = |right: &Right| may(held, *right, &[]);
    Right::ALL.into_iter().filter(is_held).collect()
}

/// Begins a session of this user and puts its cookie into the answer.
pub(crate) async fn open(db: &Db, user: &UserId, answer: Response) -> Result<Response, Response> {
    let token = bh_auth::new_token().map_err(|problem| auth_failed(&problem))?;
    db.create_session(&bh_auth::token_hash(&token), user, VALID_SECONDS)
        .await
        .map_err(|why| query_failed(&why))?;
    Ok(answer.with_cookie(SESSION_COOKIE, &token, VALID_SECONDS))
}

impl Sessions {
    pub(crate) fn passwords(&self) -> &Passwords {
        &self.passwords
    }

    /// The user of a session, if it is one that has not ended.
    async fn user(&self, token: &str) -> Option<User> {
        if !is_token(token) {
            return None;
        }
        let found = match self.database.state() {
            Ok(db) => db
                .session_user(&bh_auth::token_hash(token))
                .await
                .map_err(|why| why.api_error()),
            Err(why) => Err(why),
        };
        let mut trouble = self.trouble.lock().unwrap_or_else(PoisonError::into_inner);
        match found {
            Ok(user) => {
                *trouble = None;
                user
            }
            Err(why) => {
                if is_news(&mut trouble, &why) {
                    bh_log::warn!("Nobody who is signed in can be recognised: {}", why.error);
                }
                None
            }
        }
    }

    /// Whether the session of a connection that is still open has ended. As long as the database
    /// is away nobody knows, and that ends nothing.
    pub(crate) async fn is_over(&self, token: &str) -> bool {
        if !is_token(token) {
            return true;
        }
        let Ok(db) = self.database.state() else {
            return false;
        };
        let found = db.session_user(&bh_auth::token_hash(token)).await;
        matches!(found, Ok(None))
    }

    /// The user, when name and password are right.
    async fn check(&self, db: &Db, name: &str, password: String) -> Result<Option<User>, Response> {
        // No user has a name that breaks the rule, and the database may choke on it.
        let known = if check_user_name(name).is_ok() {
            db.user_login(name)
                .await
                .map_err(|why| query_failed(&why))?
        } else {
            None
        };
        let (user, stored) = known.unzip();
        let is_right = self.passwords.verify(password, stored).await?;
        Ok(user.filter(|_| is_right))
    }

    fn failures(&self) -> MutexGuard<'_, Failures> {
        self.failures.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Takes sessions that are over out of the database. They no longer count before that.
async fn clean(database: &Database) {
    loop {
        sleep(CLEAN_PAUSE).await;
        // Without a database there is nothing to do, and its health part says why.
        let Ok(db) = database.state() else { continue };
        match db.end_expired_sessions().await {
            Ok(0) => {}
            Ok(count) => bh_log::info!("{count} sessions had run out and were removed."),
            Err(why) => bh_log::warn!("Sessions that ran out could not be removed: {why}"),
        }
    }
}

fn is_token(text: &str) -> bool {
    (1..=MAX_TOKEN).contains(&text.len()) && text.chars().all(|c| c.is_ascii_graphic())
}

/// Whether this is another trouble than the last one, which it then becomes.
fn is_news(last: &mut Option<String>, why: &ApiError) -> bool {
    let is_news = last.as_deref() != Some(why.code.as_str());
    if is_news {
        *last = Some(why.code.clone());
    }
    is_news
}

/// `None` is this computer.
pub(crate) fn address(caller: &Caller) -> Option<IpAddr> {
    match caller {
        Caller::Network { addr, .. } => Some(addr.ip().to_canonical()),
        Caller::Local { .. } => None,
    }
}

pub(crate) fn place(from: Option<IpAddr>) -> String {
    from.map_or_else(|| "this computer".to_owned(), |address| address.to_string())
}

/// The beginning of a name that a stranger chose, for the log.
fn start(name: &str) -> String {
    bh_log::scrub(&name.chars().take(100).collect::<String>())
}

fn wrong_login() -> Response {
    Response::error(
        401,
        "session.wrong_login",
        "Nobody was signed in, because the name or the password is wrong: check both and try \
         again.",
    )
}

fn nobody() -> Response {
    Response::error(
        401,
        "session.none",
        "Nobody is signed in, or the session has ended: sign in and try again.",
    )
}

fn too_many(wait: Duration) -> Response {
    // Rounded up: who waits as long as it says must not be refused again.
    let seconds = wait.as_millis().div_ceil(1000);
    Response::error(
        429,
        "session.too_many_attempts",
        format!(
            "This sign-in was not tried, because too many before it failed: wait {seconds} \
             seconds and try again."
        ),
    )
    .with_value("seconds", seconds.to_string())
}

#[cfg(test)]
mod tests {
    use bh_model::access::{BuiltInRole, Scope};
    use bh_model::id::SiteId;
    use serde_json::json;

    use super::*;
    use crate::testing::{Browser, Running, code_of};

    #[test]
    fn a_cookie_is_looked_up_only_when_it_can_be_a_token() {
        assert!(is_token(&bh_auth::new_token().unwrap()));
        assert!(is_token(&"a".repeat(MAX_TOKEN)));
        let too_long = "a".repeat(MAX_TOKEN + 1);
        for bad in ["", "a b", "a\0", "é", &too_long] {
            assert!(!is_token(bad), "{bad:?}");
        }
    }

    #[test]
    fn only_a_grant_on_the_whole_installation_gives_rights_everywhere() {
        let site = SiteId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap();
        let held = |scope| Held {
            role: BuiltInRole::Administrator,
            scope,
        };
        assert_eq!(rights_everywhere(&[held(Scope::Installation)]), Right::ALL);
        assert!(rights_everywhere(&[held(Scope::Site(site))]).is_empty());
        assert!(rights_everywhere(&[]).is_empty());
    }

    #[test]
    fn the_same_trouble_is_news_once() {
        let mut last = None;
        let why = |code| ApiError::new(code, "No.");
        assert!(is_news(&mut last, &why("database.connecting")));
        assert!(!is_news(&mut last, &why("database.connecting")));
        assert!(is_news(&mut last, &why("database.unreachable")));
    }

    #[test]
    fn the_wait_is_given_in_whole_seconds_and_never_too_short() {
        for (wait, seconds) in [(1, "1"), (1000, "1"), (1001, "2"), (300_000, "300")] {
            let refusal = too_many(Duration::from_millis(wait));
            assert_eq!(refusal.status(), 429);
            assert_eq!(code_of(&refusal), "session.too_many_attempts");
            let error: ApiError = serde_json::from_slice(refusal.body()).unwrap();
            assert_eq!(error.values["seconds"], seconds);
        }
    }

    #[tokio::test]
    async fn without_a_database_nobody_is_signed_in() {
        let running = Running::start(None, crate::features).await;
        let mut browser = Browser::new(&running);
        let login = json!({ "name": "admin", "password": "only-for-this-test" });
        let answer = browser.call("POST", "/api/session", Some(&login)).await;
        assert_eq!(answer.refusal(), (503, "database.not_set".to_owned()));
        let answer = browser.call("POST", "/api/session", Some(&json!({}))).await;
        assert_eq!(answer.refusal(), (400, "http.bad_json".to_owned()));

        browser.cookie = Some("0123456789abcdef".to_owned());
        for method in ["GET", "DELETE"] {
            let answer = browser.call(method, "/api/session", None).await;
            assert_eq!(answer.refusal(), (401, "session.none".to_owned()));
        }
        running.end().await;
    }
}
