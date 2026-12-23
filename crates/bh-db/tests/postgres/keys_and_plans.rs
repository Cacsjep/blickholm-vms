//! Access keys, and the plans that wait for a person.

use bh_db::{Db, DbError};
use bh_model::action::Value;
use bh_model::id::{KeyId, UserId};
use bh_model::key::MAX_KEYS;
use bh_model::name::DisplayName;
use bh_model::plan::{MAX_WAITING, NewPlan, PlanState};

use super::access::administrators;
use super::{migrated, plain, with_database};

const SEALED: &[u8] = &[0, 7, 255];

async fn user(db: &Db) -> UserId {
    let group = administrators(db).await;
    db.create_user("one", "hash", &group).await.unwrap().id
}

fn named(name: &str) -> DisplayName {
    DisplayName::parse(name).unwrap()
}

async fn plan(db: &Db, key: &KeyId, user: &UserId) -> NewPlan {
    NewPlan {
        id: db.new_id().await.unwrap(),
        key: key.clone(),
        user: user.clone(),
        action: "system.show".to_owned(),
        kind: None,
        targets: Vec::new(),
        // Every action has an object here, and the column takes no null.
        with: Value::Object(Default::default()),
        shown: Value::List(vec![Value::Whole(1)]),
    }
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_key_is_found_by_its_hash_until_it_ends() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let user = user(&db).await;
        let add = |name: &str, hash: String| {
            let (db, user, name) = (db.clone(), user.clone(), named(name));
            async move { db.add_access_key(&user, &name, &hash, 30).await }
        };
        let id = add("Reports", "h".to_owned()).await.unwrap().unwrap();
        let again = add("REPORTS", "i".to_owned()).await.unwrap_err();
        assert!(matches!(again, DbError::Duplicate { .. }), "{again}");
        assert_eq!(db.access_keys().await.unwrap()[0].last_used_at, None);

        assert_eq!(db.use_access_key("i").await.unwrap(), None);
        let key = db.use_access_key("h").await.unwrap().unwrap();
        assert_eq!((&key.id, &key.user.id, key.is_over), (&id, &user, false));
        assert!(key.ends_at > key.made_at);
        let key = db.access_key(&id).await.unwrap().unwrap();
        assert!(key.last_used_at.is_some());

        for number in 1..MAX_KEYS {
            let made = add(&format!("n{number}"), format!("n{number}")).await;
            assert!(made.unwrap().is_some());
        }
        assert_eq!(add("more", "more".to_owned()).await.unwrap(), None);

        let over = "update bh_access_key set ends_at = now() where token_hash = 'h'";
        plain(&options).await.batch_execute(over).await.unwrap();
        assert_eq!(db.use_access_key("h").await.unwrap(), None);
        assert!(db.access_key(&id).await.unwrap().unwrap().is_over);
        assert!(db.end_access_key(&id, "one").await.unwrap());
        assert!(!db.end_access_key(&id, "one").await.unwrap());
        assert_eq!(db.access_key(&id).await.unwrap(), None);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_plan_is_decided_once() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let user = user(&db).await;
        let key = db.add_access_key(&user, &named("Reports"), "h", 30).await;
        let key = key.unwrap().unwrap();
        let new = plan(&db, &key, &user).await;
        assert!(db.add_plan(&new, SEALED).await.unwrap());
        assert!(db.add_plan(&new, SEALED).await.unwrap(), "safe twice");
        assert_eq!(db.plans(&user).await.unwrap().len(), 1);
        let found = db.plan(&new.id).await.unwrap().unwrap();
        assert_eq!(
            (found.plan.state, found.plan.version),
            (PlanState::Waiting, 1)
        );
        assert_eq!(
            (found.plan.key.as_str(), found.shown),
            ("Reports", new.shown)
        );
        let sealed = db.plan_inputs(&new.id).await.unwrap();
        assert_eq!(sealed.as_deref(), Some(SEALED));

        db.show_plan_again(&new.id, 1, &Value::Null).await.unwrap();
        let decide = |version, state| db.decide_plan(&new.id, version, state, "one");
        assert!(!decide(1, PlanState::Confirmed).await.unwrap());
        let (one, other) = tokio::join!(
            decide(2, PlanState::Confirmed),
            decide(2, PlanState::Refused)
        );
        assert!(one.unwrap() != other.unwrap(), "only one of them counts");
        assert_eq!(db.plan_inputs(&new.id).await.unwrap(), None);
        db.save_plan_results(&new.id, &Value::Whole(3))
            .await
            .unwrap();
        let found = db.plan(&new.id).await.unwrap().unwrap();
        assert_eq!(found.results, Value::Whole(3));
        assert_eq!(found.plan.ended_by.as_deref(), Some("one"));
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn plans_end_with_their_time_and_with_their_key() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let user = user(&db).await;
        let key = db.add_access_key(&user, &named("Reports"), "h", 30).await;
        let key = key.unwrap().unwrap();
        for _ in 0..MAX_WAITING {
            let new = plan(&db, &key, &user).await;
            assert!(db.add_plan(&new, SEALED).await.unwrap());
        }
        let mut more = plan(&db, &key, &user).await;
        more.targets = vec!["b".to_owned(), "a".to_owned()];
        assert!(!db.add_plan(&more, SEALED).await.unwrap());

        let late = "update bh_plan set ends_at = now()
            where id = (select id from bh_plan order by id limit 1)";
        let admin = plain(&options).await;
        admin.batch_execute(late).await.unwrap();
        assert!(db.add_plan(&more, SEALED).await.unwrap());
        assert_eq!(db.plan_targets(&more.id).await.unwrap(), more.targets);
        let count = |plans: &[bh_model::plan::Plan], state: PlanState| {
            plans.iter().filter(|plan| plan.state == state).count()
        };
        let plans = db.plans(&user).await.unwrap();
        assert_eq!(count(&plans, PlanState::Expired), 1);
        assert_eq!(plans[0].state, PlanState::Waiting, "they come first");

        db.end_access_key(&key, "one").await.unwrap();
        let plans = db.plans(&user).await.unwrap();
        assert_eq!(count(&plans, PlanState::Refused), MAX_WAITING);
        let last = plan(&db, &key, &user).await;
        assert!(
            !db.add_plan(&last, SEALED).await.unwrap(),
            "no key, no plan"
        );

        let old = "update bh_plan set ends_at = now() - interval '31 days'";
        admin.batch_execute(old).await.unwrap();
        assert!(db.plans(&user).await.unwrap().is_empty());
    })
    .await;
}
