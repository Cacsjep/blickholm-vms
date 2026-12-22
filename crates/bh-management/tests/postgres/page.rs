//! The first set-up, signing in and out, and what a signed-in user reaches, as a browser does it.

use std::time::Duration;

use bh_management::features_with;
use bh_management::session::{Limits, SignedIn};
use bh_management::setup::Needed;
use bh_management::system::SystemView;
use bh_model::access::Right;
use bh_model::error::ApiError;
use serde_json::{Value, json};
use tokio::time::sleep;

use super::testing::{Answer, Browser, Running};
use super::{ready, with_database};

const NAME: &str = "admin";
const PASSWORD: &str = "Only-for-this-test-7319";

pub(super) async fn start(settings: bh_config::Database, limits: Limits) -> Running {
    let running = Running::start(Some(settings), |node| features_with(node, limits)).await;
    ready(&running.node).await;
    running
}

/// Makes the first user and gives back the browser in which they are signed in.
pub(super) async fn set_up(running: &Running) -> Browser {
    let mut browser = Browser::new(running);
    let answer = first_user(&mut browser, NAME, PASSWORD).await;
    assert_eq!(answer.status, 201);
    browser
}

async fn first_user(browser: &mut Browser, name: &str, password: &str) -> Answer {
    let body = json!({ "name": name, "password": password });
    browser.call("POST", "/api/setup", Some(&body)).await
}

async fn sign_in(browser: &mut Browser, name: &str, password: &str) -> Answer {
    let body = json!({ "name": name, "password": password });
    browser.call("POST", "/api/session", Some(&body)).await
}

fn refusal(status: u16, code: &str) -> (u16, String) {
    (status, code.to_owned())
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn the_first_user_is_made_once() {
    with_database(|settings| async move {
        let running = start(settings, Limits::default()).await;
        let mut browser = Browser::new(&running);
        let needed: Needed = browser.call("GET", "/api/setup", None).await.json();
        assert!(needed.needed);
        let local: Needed = running.client.get_json("/local/setup").await.unwrap();
        assert!(local.needed);

        let answer = first_user(&mut browser, "", PASSWORD).await;
        assert_eq!(answer.refusal(), refusal(400, "user.name_invalid"));
        let answer = first_user(&mut browser, NAME, "a").await;
        assert_eq!(answer.refusal(), refusal(400, "user.password_weak"));
        assert_eq!(browser.cookie, None);

        // An older page still sends a code.
        let body = json!({ "code": "ABCD-EFGH", "name": NAME, "password": PASSWORD });
        let answer = browser.call("POST", "/api/setup", Some(&body)).await;
        assert_eq!(answer.status, 201);
        let made: SignedIn = answer.json();
        assert_eq!(made.user.name, NAME);
        let every = [
            Right::See,
            Right::Configure,
            Right::Operate,
            Right::ManageAccess,
        ];
        assert_eq!(made.user.rights, every);
        let shown: SignedIn = browser.call("GET", "/api/session", None).await.json();
        assert_eq!(shown, made);

        let answer = first_user(&mut Browser::new(&running), "other", PASSWORD).await;
        assert_eq!(answer.refusal(), refusal(409, "setup.not_needed"));
        let needed: Needed = browser.call("GET", "/api/setup", None).await.json();
        assert!(!needed.needed);
        let local: Needed = running.client.get_json("/local/setup").await.unwrap();
        assert!(!local.needed);
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_user_signs_in_sees_the_system_and_signs_out() {
    with_database(|settings| async move {
        let running = start(settings, Limits::default()).await;
        set_up(&running).await;
        let mut browser = Browser::new(&running);
        for (name, password) in [(NAME, "wrong"), ("nobody", PASSWORD), ("a\0b", PASSWORD)] {
            let answer = sign_in(&mut browser, name, password).await;
            assert_eq!(answer.refusal(), refusal(401, "session.wrong_login"));
        }

        let answer = sign_in(&mut browser, NAME, PASSWORD).await;
        assert_eq!(answer.status, 200);
        assert_eq!(answer.json::<SignedIn>().user.name, NAME);
        let cookie = answer.header("set-cookie").unwrap().to_ascii_lowercase();
        assert!(cookie.contains("max-age=43200"), "it lasts 12 hours");
        let token = browser.cookie.clone();
        let answer = browser.call("GET", "/api/session", None).await;
        let renewed = answer.header("set-cookie").unwrap().to_ascii_lowercase();
        assert_eq!(renewed, cookie);

        let answer = browser.call("GET", "/api/system", None).await;
        assert_eq!(answer.status, 200);
        let system: SystemView = answer.json();
        assert_eq!(system.management.info, running.node.info());
        assert_eq!(
            system.management.running_since,
            running.node.running_since()
        );
        assert!(
            system
                .management
                .parts
                .iter()
                .any(|part| part.name == "database")
        );
        assert!(system.servers.is_empty() && system.servers_error.is_none());
        // Without an error the field is left out.
        assert!(answer.json::<Value>().get("servers_error").is_none());

        assert_eq!(
            browser.call("DELETE", "/api/session", None).await.status,
            204
        );
        assert_eq!(browser.cookie, None);
        // The session itself has ended, not only its cookie.
        browser.cookie = token;
        let answer = browser.call("GET", "/api/system", None).await;
        assert_eq!(answer.refusal(), refusal(401, "session.none"));
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn after_failures_even_the_right_password_waits() {
    with_database(|settings| async move {
        let limits = Limits {
            failures: 2,
            first_wait: Duration::from_secs(2),
            ..Limits::default()
        };
        let running = start(settings, limits).await;
        set_up(&running).await;
        let mut browser = Browser::new(&running);
        for _ in 0..2 {
            let answer = sign_in(&mut browser, NAME, "wrong").await;
            assert_eq!(answer.refusal(), refusal(401, "session.wrong_login"));
        }
        let answer = sign_in(&mut browser, NAME, PASSWORD).await;
        assert_eq!(answer.refusal(), refusal(429, "session.too_many_attempts"));
        assert!(answer.json::<ApiError>().values.contains_key("seconds"));
        assert_eq!(browser.cookie, None);

        sleep(limits.first_wait).await;
        assert_eq!(sign_in(&mut browser, NAME, PASSWORD).await.status, 200);
        running.end().await;
    })
    .await;
}
