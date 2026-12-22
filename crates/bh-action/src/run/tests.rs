use std::collections::BTreeMap;
use std::sync::Mutex;

use bh_model::access::{BuiltInRole, Scope};
use bh_model::action::{Effect, Gives, Input, Runs, Selection, Type};
use bh_model::error::is_code;
use bh_model::id::{ServerId, SiteId, UserId};
use bh_model::name::DisplayName;
use bh_model::user::User;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use super::*;
use crate::{Done, Later, NoInputs, Order, Way};

/// Servers one and two lie in the site `HERE`, three in `THERE`, four waits and lies nowhere.
const ONE: &str = "00000000-0000-4000-8000-00000000000a";
const TWO: &str = "00000000-0000-4000-8000-00000000000b";
const THREE: &str = "00000000-0000-4000-8000-00000000000c";
const FOUR: &str = "00000000-0000-4000-8000-00000000000d";
const UNKNOWN: &str = "00000000-0000-4000-8000-00000000000e";
const HERE: &str = "00000000-0000-4000-8000-000000000001";
const THERE: &str = "00000000-0000-4000-8000-000000000002";

const SECRET: &str = "correct horse";

const SET: Action = Action {
    name: "server.set",
    sentence: "Changes a server.",
    inputs: &[
        Input::needed("name", Type::Text { longest: 100 }, "Its name."),
        Input::optional("password", Type::Secret { longest: 100 }, "Its password."),
    ],
    gives: Gives::Thing(Kind::Server),
    right: Right::Operate,
    target: Target::Many(Kind::Server),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

const SHOW: Action = Action {
    name: "system.show",
    sentence: "Shows the system.",
    inputs: &[],
    gives: Gives::Value,
    right: Right::See,
    target: Target::None,
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

#[derive(Deserialize)]
struct Set {
    name: DisplayName,
    password: Option<String>,
}

/// What the audit log got, as plain values.
#[derive(Debug, PartialEq)]
struct Written {
    user: String,
    action: &'static str,
    target: Option<String>,
    trial: bool,
    ended: Ended,
    changed: (Json, Json),
}

#[derive(Default)]
struct Fake {
    held: Vec<Held>,
    selection: Option<Vec<String>>,
    is_broken: bool,
    written: Mutex<Vec<Written>>,
}

impl Fake {
    fn with(scope: Scope) -> Self {
        Self {
            held: vec![Held {
                role: BuiltInRole::Administrator,
                scope,
            }],
            ..Self::default()
        }
    }

    fn written(&self) -> Vec<Written> {
        std::mem::take(&mut *self.written.lock().unwrap())
    }
}

impl Host for Fake {
    fn held<'a>(&'a self, _: &'a Caller) -> Later<'a, Result<Vec<Held>, ApiError>> {
        Box::pin(async move {
            if self.is_broken {
                return Err(ApiError::new("database.away", "The database is away."));
            }
            Ok(self.held.clone())
        })
    }

    fn lines<'a>(
        &'a self,
        kind: Kind,
        ids: &'a [String],
    ) -> Later<'a, Result<BTreeMap<String, Vec<SiteId>>, ApiError>> {
        assert_eq!(kind, Kind::Server);
        let all = [
            (ONE, vec![site(HERE)]),
            (TWO, vec![site(HERE)]),
            (THREE, vec![site(THERE)]),
            (FOUR, vec![]),
        ];
        let found = all
            .into_iter()
            .map(|(id, line)| (id.to_owned(), line))
            .filter(|(id, _)| ids.contains(id))
            .collect();
        Box::pin(async move { Ok(found) })
    }

    fn select<'a>(
        &'a self,
        _: Kind,
        _: &'a Selection,
    ) -> Later<'a, Result<Option<Vec<String>>, ApiError>> {
        Box::pin(async move { Ok(self.selection.clone()) })
    }

    fn record<'a>(&'a self, entry: Entry<'a>) -> Later<'a, ()> {
        self.written.lock().unwrap().push(Written {
            user: entry.caller.user.name.clone(),
            action: entry.action,
            target: entry.target.map(|(_, id)| id.to_owned()),
            trial: entry.trial,
            ended: entry.ended,
            changed: (entry.before, entry.after),
        });
        Box::pin(async move {})
    }
}

/// Which targets the handler ran for, and whether as a trial.
type Ran = Arc<Mutex<Vec<(String, bool)>>>;

/// The handler of `server.set` fails for server two. It is careless with the password.
fn catalogue() -> (Catalogue, Ran) {
    let ran = Ran::default();
    let seen = Arc::clone(&ran);
    let mut catalogue = Catalogue::new();
    catalogue
        .register(SET, move |order: Order<Set>| {
            let seen = Arc::clone(&seen);
            async move {
                let id: ServerId = order.id()?;
                let id = id.as_str().to_owned();
                seen.lock().unwrap().push((id.clone(), order.trial));
                let password = order.inputs.password.clone();
                if id == TWO {
                    let said = password.unwrap_or_default();
                    return Err(ApiError::new("server.away", "It is away.").with("said", said));
                }
                let name = serde_json::to_value(&order.inputs.name).unwrap();
                let done = Done::giving(&json!({"kind": "server", "name": name}))?;
                Ok(done.changed(
                    json!({"name": "old"}),
                    json!({"name": name, "login": [format!("root:{}", password.unwrap_or_default())]}),
                ))
            }
        })
        .unwrap();
    catalogue
        .register(SHOW, |order: Order<NoInputs>| async move {
            assert_eq!(order.id::<ServerId>().unwrap_err().code, "action.no_target");
            Done::giving(&7)
        })
        .unwrap();
    (catalogue, ran)
}

fn site(id: &str) -> SiteId {
    SiteId::parse(id).unwrap()
}

fn caller(way: Way) -> Caller {
    Caller {
        user: User {
            id: UserId::parse(ONE).unwrap(),
            name: "Jörg".to_owned(),
        },
        way,
    }
}

fn call(body: Json) -> Call {
    serde_json::from_value(body).unwrap()
}

fn set(ids: &[&str]) -> Call {
    call(json!({"targets": {"ids": ids}, "with": {"name": "REC", "password": SECRET}}))
}

async fn run(host: &Fake, name: &str, call: Call) -> Result<Answer, Refusal> {
    let (catalogue, _) = catalogue();
    catalogue
        .run(host, caller(Way::Page), name, call, false)
        .await
}

fn codes(answer: &Answer) -> Vec<&str> {
    let states = answer.results.iter().map(|outcome| &outcome.state);
    states
        .map(|state| match state {
            State::Done(_) => "done",
            State::Failed { error } => error.code.as_str(),
        })
        .collect()
}

#[tokio::test]
async fn each_target_has_its_own_result() {
    let host = Fake::with(Scope::Installation);
    let answer = run(&host, "server.set", set(&[ONE, TWO, FOUR])).await;
    let answer = answer.unwrap();
    assert_eq!(codes(&answer), ["done", "server.away", "done"]);
    let json = serde_json::to_value(&answer).unwrap();
    assert_eq!(
        json["results"][0],
        json!({"target": ONE, "state": "done", "thing": {"kind": "server", "name": "REC"}})
    );
    assert_eq!(json["results"][1]["state"], "failed");
    assert_eq!(json["results"][1]["error"]["code"], "server.away");
    assert_eq!(json["results"][1]["error"]["values"]["said"], "***");
}

#[tokio::test]
async fn every_target_is_written_down_without_the_secret() {
    let host = Fake::with(Scope::Installation);
    let answer = run(&host, "server.set", set(&[ONE, TWO, UNKNOWN])).await;
    answer.unwrap();
    let written = host.written();
    assert!(!format!("{written:?}").contains(SECRET), "{written:?}");
    let entry = |target: &str, ended, changed| Written {
        user: "Jörg".to_owned(),
        action: "server.set",
        target: Some(target.to_owned()),
        trial: false,
        ended,
        changed,
    };
    let failed = |code: &str| Ended::Failed {
        code: code.to_owned(),
    };
    let after = json!({"name": "REC", "login": ["root:***"]});
    assert_eq!(
        written,
        [
            entry(ONE, Ended::Done, (json!({"name": "old"}), after)),
            entry(TWO, failed("server.away"), (Json::Null, Json::Null)),
            entry(
                UNKNOWN,
                failed("targets.not_found"),
                (Json::Null, Json::Null)
            ),
        ]
    );
}

#[tokio::test]
async fn what_may_not_be_seen_is_not_found() {
    let host = Fake::with(Scope::Site(site(HERE)));
    let answer = run(&host, "server.set", set(&[ONE, THREE, FOUR, UNKNOWN])).await;
    assert_eq!(
        codes(&answer.unwrap()),
        [
            "done",
            "targets.not_found",
            "targets.not_found",
            "targets.not_found"
        ]
    );
}

#[tokio::test]
async fn without_a_target_only_the_whole_installation_counts() {
    let show = || call(json!({}));
    let host = Fake::with(Scope::Installation);
    let answer = run(&host, "system.show", show()).await.unwrap();
    assert_eq!(
        serde_json::to_value(&answer).unwrap(),
        json!({"results": [{"state": "done", "value": 7}]})
    );
    let host = Fake::with(Scope::Site(site(HERE)));
    let answer = run(&host, "system.show", show()).await.unwrap();
    assert_eq!(codes(&answer), ["action.not_allowed"]);
    let State::Failed { error } = &answer.results[0].state else {
        panic!("it ran");
    };
    assert_eq!(error.values["right"], "see");
    let written = host.written();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].target, None);
}

#[tokio::test]
async fn an_id_named_twice_runs_once() {
    let host = Fake::with(Scope::Installation);
    let upper = ONE.to_ascii_uppercase();
    let (catalogue, ran) = catalogue();
    let call = set(&[&upper, THREE, ONE]);
    let answer = catalogue
        .run(&host, caller(Way::Page), "server.set", call, false)
        .await;
    assert_eq!(answer.unwrap().results.len(), 2);
    let ran = ran.lock().unwrap().clone();
    assert_eq!(ran, [(ONE.to_owned(), false), (THREE.to_owned(), false)]);
}

#[tokio::test]
async fn a_trial_reaches_the_handler_and_shows_what_would_change() {
    let host = Fake::with(Scope::Installation);
    let (catalogue, ran) = catalogue();
    let answer = catalogue
        .run(&host, caller(Way::Page), "server.set", set(&[ONE]), true)
        .await
        .unwrap();
    assert_eq!(*ran.lock().unwrap(), [(ONE.to_owned(), true)]);
    let json = serde_json::to_value(&answer).unwrap();
    assert_eq!(json["results"][0]["before"]["name"], "old");
    assert_eq!(json["results"][0]["after"]["name"], "REC");
    assert!(!json.to_string().contains(SECRET), "{json}");
    assert!(host.written()[0].trial);
}

#[tokio::test]
async fn a_program_reads_but_changes_nothing() {
    let host = Fake::with(Scope::Installation);
    let (catalogue, ran) = catalogue();
    let key = || Way::Mcp {
        key: "Reports".to_owned(),
    };
    for way in [key(), Way::Agent] {
        for trial in [false, true] {
            let answer = catalogue
                .run(&host, caller(way.clone()), "server.set", set(&[ONE]), trial)
                .await;
            let Err(Refusal::NeedsConsent(error)) = answer else {
                panic!("{way:?} was not refused");
            };
            assert_eq!(error.code, "action.needs_consent");
        }
    }
    assert!(ran.lock().unwrap().is_empty());
    let answer = catalogue
        .run(&host, caller(key()), "system.show", call(json!({})), false)
        .await;
    assert_eq!(codes(&answer.unwrap()), ["done"]);
}

#[tokio::test]
async fn a_selection_is_limited_to_what_may_be_seen() {
    let body = || call(json!({"targets": {"where": {"site": HERE}}, "with": {"name": "REC"}}));
    let mut host = Fake::with(Scope::Site(site(HERE)));
    let refusal = run(&host, "server.set", body()).await.unwrap_err();
    assert_eq!(refusal.into_error().code, "targets.selection_unsupported");

    host.selection = Some(vec![ONE.to_owned(), THREE.to_owned()]);
    let answer = run(&host, "server.set", body()).await.unwrap();
    assert_eq!(codes(&answer), ["done"]);
    assert_eq!(answer.results[0].target.as_deref(), Some(ONE));

    host.selection = Some(vec![ONE.to_owned(); MAX_TARGETS + 1]);
    let refusal = run(&host, "server.set", body()).await.unwrap_err();
    assert_eq!(refusal.into_error().code, "targets.too_many");
}

#[tokio::test]
async fn a_call_that_does_not_fit_runs_nothing() {
    let host = Fake::with(Scope::Installation);
    let cases = [
        ("server.sett", json!({}), "action.not_found"),
        ("server.set", json!({}), "input.missing"),
        (
            "server.set",
            json!({"with": {"name": "REC"}}),
            "targets.missing",
        ),
        (
            "system.show",
            json!({"with": {"all": true}}),
            "input.unknown",
        ),
        // The constant takes 100 characters, a display name has at most 64.
        (
            "server.set",
            json!({"targets": {"ids": [ONE]}, "with": {"name": "x".repeat(65)}}),
            "action.inputs_invalid",
        ),
    ];
    for (name, body, code) in cases {
        let refusal = run(&host, name, call(body)).await.unwrap_err();
        assert_eq!(
            matches!(refusal, Refusal::NotFound(_)),
            code == "action.not_found"
        );
        let error = refusal.into_error();
        assert_eq!(error.code, code);
        assert!(is_code(&error.code), "{code}");
    }
    assert!(host.written().is_empty());
}

#[tokio::test]
async fn a_refused_input_beside_a_secret_is_not_repeated() {
    let host = Fake::with(Scope::Installation);
    let name = "x".repeat(65);
    let body = json!({"targets": {"ids": [ONE]}, "with": {"name": name, "password": SECRET}});
    let refusal = run(&host, "server.set", call(body)).await.unwrap_err();
    let error = refusal.into_error();
    assert_eq!(error.code, "action.inputs_invalid");
    assert!(!error.error.contains("xxx"), "{}", error.error);
}

#[tokio::test]
async fn unknown_rights_are_no_rights() {
    let host = Fake {
        is_broken: true,
        ..Fake::with(Scope::Installation)
    };
    let refusal = run(&host, "server.set", set(&[ONE])).await.unwrap_err();
    assert!(matches!(refusal, Refusal::Service(_)), "{refusal:?}");
}
