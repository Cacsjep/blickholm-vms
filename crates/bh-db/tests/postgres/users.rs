//! Users, the first set-up and sessions.

use bh_db::{Db, DbError};
use bh_model::access::Scope;

use super::access::administrators;
use super::{migrated, plain, with_database};

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn users_are_created_and_found_by_their_name_in_any_case() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let group = administrators(&db).await;
        assert_eq!(db.user_count().await.unwrap(), 0);
        let user = db.create_user("Jörg", "hash one", &group).await.unwrap();
        assert_eq!(user.name, "Jörg");
        assert_eq!(db.user_count().await.unwrap(), 1);
        let found = db.user_login("JÖRG").await.unwrap();
        assert_eq!(found, Some((user.clone(), "hash one".to_owned())));
        assert_eq!(db.user_login("other").await.unwrap(), None);

        let taken = db
            .create_user("jörg", "hash two", &group)
            .await
            .unwrap_err();
        assert!(matches!(taken, DbError::Duplicate { .. }), "{taken}");
        // The second run after a lost connection finds what the first one stored.
        let again = db.create_user("Jörg", "hash one", &group).await.unwrap();
        assert_eq!(again, user);
        let other = db.create_user("other", "hash three", &group).await.unwrap();
        assert_ne!(other.id, user.id);
        assert_eq!(db.user_count().await.unwrap(), 2);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn only_one_first_user_wins() {
    with_database(|options| async move {
        let one = migrated(&options).await;
        let mut others = Vec::new();
        for number in 0..8 {
            let db = Db::connect(options.clone()).await.unwrap();
            others.push(tokio::spawn(async move {
                let (name, hash) = (format!("user {number}"), format!("hash {number}"));
                let made = db.create_first_user(&name, &hash).await.unwrap();
                made.map(|user| (user, name, hash))
            }));
        }
        let mut winners = Vec::new();
        for other in others {
            winners.extend(other.await.unwrap());
        }
        assert_eq!(winners.len(), 1, "{winners:?}");
        assert_eq!(one.user_count().await.unwrap(), 1);

        let (user, name, hash) = winners.remove(0);
        let again = one.create_first_user(&name, &hash).await.unwrap();
        let held = one.held_by(&user.id).await.unwrap();
        assert_eq!(held.len(), 1, "{held:?}");
        assert_eq!(held[0].scope, Scope::Installation);
        assert_eq!(again, Some(user));
        let late = one.create_first_user("late", "hash late").await;
        assert_eq!(late.unwrap(), None);
        let group = administrators(&one).await;
        one.create_user("second", "hash second", &group)
            .await
            .unwrap();
        assert_eq!(one.user_count().await.unwrap(), 2);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_session_lives_while_it_is_used_and_ends() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let admin = plain(&options).await;
        let group = administrators(&db).await;
        let user = db.create_user("one", "hash", &group).await.unwrap();
        for token in ["used", "ended", "old"] {
            db.create_session(token, &user.id, 3600).await.unwrap();
        }
        assert_eq!(db.session_user("none").await.unwrap(), None);

        let left = "select extract(epoch from expires_at - now())::float8,
                extract(epoch from now() - last_seen)::float8
            from bh_session where token_hash = 'used'";
        for (age, moved) in [(30, false), (1800, true)] {
            let past = format!(
                "update bh_session set last_seen = now() - interval '{age} seconds',
                    expires_at = now() + interval '{} seconds' where token_hash = 'used'",
                3600 - age
            );
            admin.batch_execute(&past).await.unwrap();
            let found = db.session_user("used").await.unwrap();
            assert_eq!(found.as_ref(), Some(&user));
            let row = admin.query_one(left, &[]).await.unwrap();
            let (left, seen): (f64, f64) = (row.get(0), row.get(1));
            assert_eq!(left > 3590.0 && left <= 3600.0, moved, "{age}: {left}");
            assert_eq!(seen < 10.0, moved, "{age}: {seen}");
        }

        assert!(db.end_session("ended").await.unwrap());
        assert!(!db.end_session("ended").await.unwrap());
        assert_eq!(db.session_user("ended").await.unwrap(), None);

        admin
            .batch_execute("update bh_session set expires_at = now() where token_hash = 'old'")
            .await
            .unwrap();
        assert_eq!(db.session_user("old").await.unwrap(), None);
        assert_eq!(db.end_expired_sessions().await.unwrap(), 1);
        assert_eq!(db.end_expired_sessions().await.unwrap(), 0);
        assert!(db.session_user("used").await.unwrap().is_some());

        admin.batch_execute("delete from bh_user").await.unwrap();
        assert_eq!(db.session_user("used").await.unwrap(), None);
        assert!(!db.end_session("used").await.unwrap());
    })
    .await;
}
