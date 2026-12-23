use std::collections::BTreeMap;

use bh_action::{Done, Entry, Later, NoInputs, Order};
use bh_model::access::{BuiltInRole, Held, Right, Scope};
use bh_model::action::{Effect, Gives, Kind, Runs, Target};
use bh_model::error::ApiError;
use bh_model::id::{SiteId, UserId};
use bh_model::service::ServiceKind;
use bh_model::user::User;
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::*;
use crate::testing::{Browser, Folder, Running, open, soon};

const WAIT: Action = Action {
    name: "test.wait",
    sentence: "Waits until the test goes on.",
    inputs: &[],
    gives: Gives::Nothing,
    right: Right::Operate,
    target: Target::None,
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

/// Its caller holds everything. An entry of the audit log is told to `written`.
struct Fake {
    written: Arc<Notify>,
}

impl Host for Fake {
    fn held<'a>(&'a self, _: &'a Caller) -> Later<'a, Result<Vec<Held>, ApiError>> {
        let role = BuiltInRole::Administrator;
        let scope = Scope::Installation;
        Box::pin(async move { Ok(vec![Held { role, scope }]) })
    }

    fn lines<'a>(
        &'a self,
        _: Kind,
        _: &'a [String],
    ) -> Later<'a, Result<BTreeMap<String, Vec<SiteId>>, ApiError>> {
        Box::pin(async { Ok(BTreeMap::new()) })
    }

    fn record<'a>(&'a self, _: Entry<'a>) -> Later<'a, ()> {
        self.written.notify_one();
        Box::pin(async {})
    }
}

fn actions(folder: &Folder, catalogue: Catalogue) -> Actions {
    let node = open(ServiceKind::Management, folder);
    let mut service = Service::new();
    let database = crate::database::add(&node, &mut service);
    let (_, config) = crate::devices(&node, &database, &mut service);
    Actions {
        catalogue: Arc::new(catalogue),
        plans: crate::programs::plans(&node, &config),
        config,
        running: Arc::new(Semaphore::new(1)),
    }
}

/// Runs [`WAIT`] with an audit log that tells `written`.
async fn run(this: &Actions, written: &Arc<Notify>) -> Result<Answer, (u16, ApiError)> {
    let id = UserId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap();
    let caller = Caller {
        user: User {
            id,
            name: "admin".to_owned(),
        },
        way: Way::Page,
        from: "192.0.2.7".to_owned(),
    };
    let host = Fake {
        written: Arc::clone(written),
    };
    let call: Call = serde_json::from_value(json!({})).unwrap();
    this.clone()
        .run(host, caller, WAIT.name.to_owned(), call)
        .await
}

#[tokio::test]
async fn an_action_is_finished_and_recorded_when_its_caller_leaves() {
    let (begun, go_on, written) = <(Arc<Notify>, Arc<Notify>, Arc<Notify>)>::default();
    let mut catalogue = Catalogue::new();
    let (says, waits) = (Arc::clone(&begun), Arc::clone(&go_on));
    catalogue
        .register(WAIT, move |_: Order<NoInputs>| {
            let (says, waits) = (Arc::clone(&says), Arc::clone(&waits));
            async move {
                says.notify_one();
                waits.notified().await;
                Ok(Done::nothing())
            }
        })
        .unwrap();
    let folder = Folder::new();
    let this = actions(&folder, catalogue);

    tokio::select! {
        _ = run(&this, &written) => panic!("it cannot have ended"),
        () = soon(begun.notified()) => {}
    }
    // The caller is gone, and the only turn is still taken.
    let (status, why) = run(&this, &written).await.unwrap_err();
    assert_eq!((status, why.code.as_str()), (503, "action.busy"));
    go_on.notify_one();
    soon(written.notified()).await;
}

#[tokio::test]
async fn a_handler_that_panics_is_a_500_and_gives_its_turn_back() {
    async fn panics(_: Order<NoInputs>) -> Result<Done, ApiError> {
        panic!("on purpose")
    }
    let mut catalogue = Catalogue::new();
    catalogue.register(WAIT, panics).unwrap();
    let folder = Folder::new();
    let this = actions(&folder, catalogue);
    for _ in 0..2 {
        let (status, why) = soon(run(&this, &Arc::default())).await.unwrap_err();
        assert_eq!((status, why.code.as_str()), (500, "action.broken"));
    }
}

#[test]
fn a_refusal_has_the_status_of_its_kind() {
    let why = || ApiError::new("a.b", "No.");
    for (refusal, status) in [
        (Refusal::NotFound(why()), 404),
        (Refusal::Invalid(why()), 400),
        (Refusal::NeedsConsent(why()), 403),
        (Refusal::Service(why()), 503),
    ] {
        let (found, why) = refused(refusal);
        assert_eq!((found, why.code.as_str()), (status, "a.b"));
    }
}

#[tokio::test]
async fn who_is_not_signed_in_sees_and_does_nothing() {
    let running = Running::start(None, crate::features).await;
    let mut browser = Browser::new(&running);
    for (method, path) in [
        ("GET", "/api/actions"),
        ("POST", "/api/do/system.show"),
        ("POST", "/api/do/server.accept"),
        ("POST", "/api/do/no.such_action"),
    ] {
        let answer = browser.call(method, path, Some(&json!({}))).await;
        let expected = (401, "session.none".to_owned());
        assert_eq!(answer.refusal(), expected, "{method} {path}");
    }
    running.end().await;
}

/// The actions of this server.
fn all() -> Vec<Action> {
    let folder = Folder::new();
    let node = open(ServiceKind::Management, &folder);
    let mut service = Service::new();
    let database = crate::database::add(&node, &mut service);
    let (changes, config) = crate::devices(&node, &database, &mut service);
    let registrations = crate::registration::add(&database, &changes, &mut service);
    let plans = crate::programs::plans(&node, &config);
    let catalogue = crate::catalogue(&node, &config, &registrations, &plans);
    let catalogue = catalogue.unwrap_or_else(|mistake| panic!("{mistake}"));
    catalogue.all().copied().collect()
}

#[test]
fn every_action_can_be_added_and_has_its_right() {
    let found = all().into_iter().map(|one| (one.name, one.right));
    let expected = [
        ("archive.timeline", Right::See),
        ("device.add", Right::Configure),
        ("device.children", Right::See),
        ("device.remove", Right::Configure),
        ("device.retry", Right::Operate),
        ("device.search", Right::Configure),
        ("device.set", Right::Configure),
        ("device.trust", Right::Configure),
        ("key.add", Right::ManageAccess),
        ("key.end", Right::ManageAccess),
        ("key.list", Right::ManageAccess),
        ("motion.set", Right::Configure),
        ("plan.confirm", Right::See),
        ("plan.list", Right::See),
        ("plan.refuse", Right::See),
        ("plan.show", Right::See),
        ("rule.add", Right::Configure),
        ("rule.list", Right::See),
        ("rule.remove", Right::Configure),
        ("rule.set", Right::Configure),
        ("sensor.show", Right::See),
        ("server.accept", Right::Operate),
        ("server.children", Right::See),
        ("server.refuse", Right::Operate),
        ("server.remove", Right::Configure),
        ("storage.list", Right::See),
        ("storage.set", Right::Configure),
        ("stream.set", Right::Configure),
        ("stream.state", Right::See),
        ("system.show", Right::See),
    ];
    assert_eq!(found.collect::<Vec<_>>(), expected);
}

#[test]
fn every_action_has_its_texts_in_every_language() {
    let files = [
        ("en.json", include_str!("../../../../web/lang/en.json")),
        ("de.json", include_str!("../../../../web/lang/de.json")),
    ];
    let mut wanted = Vec::new();
    for action in all() {
        let name = action.name;
        wanted.push(format!("action.{name}.label"));
        wanted.push(format!("action.{name}.done"));
        for input in action.inputs {
            wanted.push(format!("action.{name}.{}.label", input.name));
        }
    }
    let mut missing = Vec::new();
    for (file, text) in files {
        let texts: Value = serde_json::from_str(text).unwrap();
        for key in &wanted {
            let text = texts.get(key).and_then(Value::as_str).unwrap_or_default();
            if text.trim().is_empty() {
                missing.push(format!("{file}: {key}"));
            }
        }
    }
    assert!(missing.is_empty(), "Texts are missing: {missing:#?}");
}
