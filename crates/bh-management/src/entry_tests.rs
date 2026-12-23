//! The routes of `bh-signin` and of the registrations in `bh-devices`, in the service they run in.

use bh_model::registration::RegistrationRequest;
use bh_model::server::Server;
use bh_model::service::{HostName, RecordingRole, ServiceKind};
use bh_tls::Trust;
use serde_json::{Value, json};

use crate::setup::Needed;
use crate::testing::{Browser, Folder, Running, open, refused};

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

#[tokio::test]
async fn without_a_database_the_set_up_says_why() {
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

#[tokio::test]
async fn without_a_database_a_registration_says_why() {
    let running = Running::start(None, crate::features).await;
    let folder = Folder::new();
    let peer = open(ServiceKind::Recording, &folder);
    let (address, trust) = (running.address.as_str(), Trust::FirstContact);
    let request = RegistrationRequest::new(
        HostName::parse("rec-01.vms.example").unwrap(),
        RecordingRole::Active,
        "192.0.2.7:7444".to_owned(),
        "0.1.0".to_owned(),
    )
    .unwrap();
    let asked = peer
        .client()
        .post_json::<_, Server>(address, "/api/registrations", &request, &trust)
        .await;
    let mut refusals = vec![refused(asked)];
    for path in ["/api/registrations/self", "/api/servers/self"] {
        let answer = peer.client().get_json::<Value>(address, path, &trust).await;
        refusals.push(refused(answer));
    }
    for (status, error) in refusals {
        assert_eq!((status, error.code.as_str()), (503, "database.not_set"));
    }
    running.end().await;
}

#[tokio::test]
async fn a_request_that_breaks_a_rule_is_a_400() {
    let running = Running::start(None, crate::features).await;
    let folder = Folder::new();
    let peer = open(ServiceKind::Recording, &folder);
    let cases = [
        ("192.0.2.7", "0.1.0", "http.bad_json"),
        ("192.0.2.7:7444", "a b", "registration.version_invalid"),
    ];
    for (address, version, code) in cases {
        let body = json!({
            "name": "rec-01", "role": "active", "address": address, "version": version
        });
        let (to, path) = (running.address.as_str(), "/api/registrations");
        let answer = peer
            .client()
            .post_json::<_, Value>(to, path, &body, &Trust::FirstContact)
            .await;
        let (status, error) = refused(answer);
        assert_eq!((status, error.code.as_str()), (400, code));
    }
    running.end().await;
}
