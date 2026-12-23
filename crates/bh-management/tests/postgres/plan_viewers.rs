//! Whom a plan is shown to. Grants at one site cannot be made in the product yet, so a host of the
//! test says what the caller holds.

use std::collections::BTreeMap;
use std::sync::Arc;

use bh_action::{Caller, Catalogue, Done, Entry, Host, Later, NoInputs, Order, State, Way};
use bh_auth::SealKey;
use bh_db::Db;
use bh_management::session::Limits;
use bh_mcp::Plans;
use bh_model::access::{BuiltInRole, Held, Right, Scope};
use bh_model::action::{Action, Effect, Gives, Runs, Target};
use bh_model::error::ApiError;
use bh_model::id::{Kind, SiteId, UserId};
use bh_model::user::User;
use serde_json::{Value, json};

use super::mcp::{program, wish};
use super::testing::Folder;
use super::{Peer, connect, page, request, with_database};

/// The site of every server here, and another one.
const HERE: &str = "00000000-0000-4000-8000-000000000001";
const THERE: &str = "00000000-0000-4000-8000-000000000002";
const STRANGER: &str = "00000000-0000-4000-8000-00000000000a";

const ACCEPT: Action = Action {
    name: "server.accept",
    sentence: "Accepts a server.",
    inputs: &[],
    gives: Gives::Nothing,
    right: Right::Operate,
    target: Target::Many(Kind::Server),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

struct Holding(Vec<Held>);

impl Host for Holding {
    fn held<'a>(&'a self, _: &'a Caller) -> Later<'a, Result<Vec<Held>, ApiError>> {
        Box::pin(async move { Ok(self.0.clone()) })
    }

    fn lines<'a>(
        &'a self,
        kind: Kind,
        ids: &'a [String],
    ) -> Later<'a, Result<BTreeMap<String, Vec<SiteId>>, ApiError>> {
        let line = match kind {
            Kind::Server => vec![SiteId::parse(HERE).unwrap()],
            _ => Vec::new(),
        };
        let lines = ids.iter().map(|id| (id.clone(), line.clone())).collect();
        Box::pin(async move { Ok(lines) })
    }

    fn record<'a>(&'a self, _: Entry<'a>) -> Later<'a, ()> {
        Box::pin(async move {})
    }
}

fn administrator(scope: Scope) -> Vec<Held> {
    let role = BuiltInRole::Administrator;
    vec![Held { role, scope }]
}

/// How many plans are listed for this user, and how opening and refusing the plan would end.
async fn seen(db: &Db, plan: &Value, user: &str, holds: &[Held]) -> (usize, String, String) {
    let (db, holds) = (db.clone(), holds.to_vec());
    let folder = Folder::new();
    // Not the key the plan is sealed with: nothing here opens its inputs.
    let key = SealKey::load_or_create(&folder.0.join("test.key"));
    let plans = Plans::new(move || Ok(db.clone()), key);
    let mut catalogue = Catalogue::new();
    let accept = |_: Order<NoInputs>| async { Ok(Done::nothing()) };
    catalogue.register(ACCEPT, accept).unwrap();
    bh_mcp::add_actions(&plans, &mut catalogue).unwrap();
    let catalogue = Arc::new(catalogue);
    plans.bind(&catalogue, move |_| Box::new(Holding(holds.clone())));

    let caller = Caller {
        user: User {
            id: UserId::parse(user).unwrap(),
            name: "one".to_owned(),
        },
        way: Way::Page,
        from: "192.0.2.7".to_owned(),
    };
    // They may use the actions for plans; which plans, is what is tested.
    let host = Holding(administrator(Scope::Installation));
    let run = |name: &'static str, body: Value| {
        let call = serde_json::from_value(body).unwrap();
        let ran = catalogue.run(&host, caller.clone(), name, call, true);
        async move { ran.await.unwrap().results.remove(0).state }
    };
    let ended = |state: State| match state {
        State::Done(_) => "done".to_owned(),
        State::Failed { error } => error.code,
    };
    let State::Done(listed) = run("plan.list", json!({})).await else {
        panic!("the list was refused");
    };
    let one = json!({ "targets": { "ids": [plan] } });
    let shown = run("plan.show", one.clone()).await;
    let refused = run("plan.refuse", one).await;
    let count = listed.things.as_array().unwrap().len();
    (count, ended(shown), ended(refused))
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_plan_is_shown_to_the_user_of_the_key_and_to_who_may_do_it() {
    with_database(|settings| async move {
        let running = page::start(settings.clone(), Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let server = peer.ask(&request("rec-01.vms.example", "0.1.0")).await;
        let (_, mut program) = program(&running, &mut browser, "Reports").await;
        let plan = wish(&mut program, &server).await;
        let db = connect(&settings).await;
        let anybody = UserId::parse(STRANGER).unwrap();
        let owner = db.plans(&anybody).await.unwrap().remove(0).user.id;

        let site = |id: &str| administrator(Scope::Site(SiteId::parse(id).unwrap()));
        let all = (1, "done".to_owned(), "done".to_owned());
        let gone = "plan.not_found".to_owned();
        let none = (0, gone.clone(), gone);
        assert_eq!(seen(&db, &plan, owner.as_str(), &[]).await, all);
        assert_eq!(seen(&db, &plan, STRANGER, &site(HERE)).await, all);
        assert_eq!(seen(&db, &plan, STRANGER, &site(THERE)).await, none);
        assert_eq!(seen(&db, &plan, STRANGER, &[]).await, none);
        running.end().await;
    })
    .await;
}
