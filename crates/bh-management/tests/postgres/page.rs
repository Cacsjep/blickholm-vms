//! The first set-up, signing in and out, and what a signed-in user reaches, as a browser does it.

use std::time::Duration;

use bh_management::features_with;
use bh_management::session::{Limits, SignedIn};
use bh_management::setup::Needed;
use bh_model::access::Right;
use bh_model::error::ApiError;
use serde_json::{Value, json};
use tokio::time::sleep;

use super::testing::{Answer, Browser, Running};
use super::{connect, plain, ready, show, with_database};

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

/// A new browser in which the first user is signed in.
pub(super) async fn sign_in_again(running: &Running) -> Browser {
    let mut browser = Browser::new(running);
    assert_eq!(sign_in(&mut browser, NAME, PASSWORD).await.status, 200);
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
        assert_eq!(made.user.rights, Right::ALL);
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

        let system = show(&mut browser).await;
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
        let [site] = system.sites.as_slice() else {
            panic!("a new installation has one site");
        };
        let expected = json!({ "id": site.id, "name": "Main site", "parent": null });
        assert_eq!(json!(site), expected);

        assert_eq!(
            browser.call("DELETE", "/api/session", None).await.status,
            204
        );
        assert_eq!(browser.cookie, None);
        // The session itself has ended, not only its cookie.
        browser.cookie = token;
        let answer = browser.call("GET", "/api/actions", None).await;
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

fn offered(answer: &Answer) -> Vec<String> {
    let answer: Value = answer.json();
    let actions = answer["actions"].as_array().unwrap();
    let names = actions.iter().map(|one| one["name"].as_str().unwrap());
    names.map(str::to_owned).collect()
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_user_is_offered_only_what_they_may_do() {
    with_database(|settings| async move {
        let running = start(settings.clone(), Limits::default()).await;
        let mut browser = set_up(&running).await;
        let answer = browser.call("GET", "/api/actions", None).await;
        // An administrator may do all there is, which a test of the catalogue names.
        let names = offered(&answer);
        let at = names.iter().position(|name| name == "server.accept");
        assert!(names.contains(&"device.add".to_owned()));
        let all: Value = answer.json();
        assert_eq!(all["actions"][at.unwrap()]["inputs"][0]["name"], "site");
        let path = "/api/do/server.unknown";
        let answer = browser.call("POST", path, Some(&json!({}))).await;
        assert_eq!(answer.refusal(), refusal(404, "action.not_found"));
        let path = "/api/do/system.show";
        let answer = browser.call("POST", path, Some(&json!({ "x": 1 }))).await;
        assert_eq!(answer.refusal(), refusal(400, "http.bad_json"));

        // A user who is in no group.
        let hash = bh_auth::hash_password(PASSWORD).unwrap();
        let db = connect(&settings).await;
        let group = db.user_groups().await.unwrap().remove(0).id;
        let made = db.create_user("guest", &hash, &group).await.unwrap();
        let leave = format!(
            "delete from bh_group_member where user_id = '{}'",
            made.id.as_str()
        );
        plain(&settings).await.batch_execute(&leave).await.unwrap();
        let mut guest = Browser::new(&running);
        assert_eq!(sign_in(&mut guest, "guest", PASSWORD).await.status, 200);
        let answer = guest.call("GET", "/api/actions", None).await;
        assert!(offered(&answer).is_empty());
        let answer = guest.call("POST", path, Some(&json!({}))).await;
        assert_eq!(answer.status, 200);
        let answer: Value = answer.json();
        assert_eq!(answer["results"][0]["state"], "failed");
        assert_eq!(answer["results"][0]["error"]["code"], "action.not_allowed");
        running.end().await;
    })
    .await;
}
