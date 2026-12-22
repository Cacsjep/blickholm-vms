//! The queries against a real Postgres: `cargo xtask test-db`, with its address in `BH_TEST_DB`
//! as `postgres://user:password@host:port/database`. The user may create databases and end the
//! connections of its own, and the server asks for the password. Every test makes a database for
//! itself and drops it.

// The exception for tests in clippy.toml does not reach the helpers of a file in tests/.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bh_db::{ConnectOptions, Db, DbError};
use bh_model::fingerprint::Fingerprint;
use bh_model::registration::{Registration, RegistrationState};
use bh_model::service::{HostName, RecordingRole};
use bh_model::user::UserRole;
use tokio_postgres::config::Host;
use tokio_postgres::{Client, Config, NoTls};

fn server() -> ConnectOptions {
    let address = std::env::var("BH_TEST_DB").expect("BH_TEST_DB must be set");
    let config: Config = address.parse().expect("BH_TEST_DB must be an address");
    let host = match config.get_hosts().first().expect("a host in BH_TEST_DB") {
        Host::Tcp(host) => host.clone(),
        #[cfg(unix)]
        Host::Unix(folder) => folder.to_str().unwrap().to_owned(),
    };
    let password = config.get_password().unwrap_or_default().to_vec();
    ConnectOptions {
        host,
        port: config.get_ports().first().copied().unwrap_or(5432),
        name: config.get_dbname().unwrap_or("postgres").to_owned(),
        user: config.get_user().expect("a user in BH_TEST_DB").to_owned(),
        password: String::from_utf8(password).unwrap(),
    }
}

/// A connection beside the one under test.
async fn plain(options: &ConnectOptions) -> Client {
    let mut config = Config::new();
    config
        .host(options.host.as_str())
        .port(options.port)
        .dbname(options.name.as_str())
        .user(options.user.as_str())
        .password(&options.password);
    let (client, connection) = config.connect(NoTls).await.unwrap();
    tokio::spawn(connection);
    client
}

/// Differs for every test and every run at the same time.
fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    format!(
        "bh_test_{}_{}_{}",
        now.as_millis(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Runs `test` with a new, empty database, which is dropped also when the test fails.
async fn with_database<F, T>(test: F)
where
    F: FnOnce(ConnectOptions) -> T,
    T: Future<Output = ()> + Send + 'static,
{
    let mut options = server();
    let admin = plain(&options).await;
    options.name = unique();
    let name = options.name.clone();
    // A name cannot be a parameter; this one is made above.
    let create = format!("create database {name}");
    admin.batch_execute(&create).await.unwrap();
    let outcome = tokio::spawn(test(options)).await;
    let drop = format!("drop database {name} with (force)");
    admin.batch_execute(&drop).await.unwrap();
    if let Err(failed) = outcome {
        std::panic::resume_unwind(failed.into_panic());
    }
}

async fn migrated(options: &ConnectOptions) -> Db {
    let db = Db::connect(options.clone()).await.unwrap();
    db.migrate().await.unwrap();
    db
}

async fn registration(db: &Db, name: &str, byte: &str) -> Registration {
    Registration {
        id: db.new_server_id().await.unwrap(),
        name: HostName::parse(name).unwrap(),
        role: RecordingRole::Active,
        address: "192.0.2.7:8443".to_owned(),
        version: "0.1.0".to_owned(),
        fingerprint: Fingerprint::parse(&byte.repeat(32)).unwrap(),
        state: RegistrationState::Pending,
    }
}

/// Ends the connections of the service, as a restart of Postgres does.
async fn end_connections(admin: &Client, database: &str) {
    let ended = admin
        .query(
            "select pg_terminate_backend(pid) from pg_stat_activity
             where datname = $1 and application_name = 'blickholm-vms'",
            &[&database],
        )
        .await
        .unwrap();
    assert!(!ended.is_empty(), "no connection of the service was found");
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn migrating_twice_applies_nothing_the_second_time() {
    with_database(|options| async move {
        let db = Db::connect(options).await.unwrap();
        assert!(db.migrate().await.unwrap() > 0);
        assert_eq!(db.migrate().await.unwrap(), 0);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn two_services_may_migrate_at_once() {
    with_database(|options| async move {
        let one = Db::connect(options.clone()).await.unwrap();
        let other = Db::connect(options).await.unwrap();
        let (one, other) = tokio::join!(one.migrate(), other.migrate());
        let (one, other) = (one.unwrap(), other.unwrap());
        assert_eq!(one.min(other), 0);
        assert!(one.max(other) > 0);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn an_older_program_refuses_a_newer_database() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let admin = plain(&options).await;
        admin
            .batch_execute("insert into bh_migration (version) values (9999)")
            .await
            .unwrap();
        let error = db.migrate().await.unwrap_err();
        assert!(
            matches!(error, DbError::SchemaNewer { found: 9999, .. }),
            "{error}"
        );
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn settings_are_kept_and_replaced() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        assert_eq!(db.setting("name").await.unwrap(), None);
        db.set_setting("name", "'; drop table bh_setting; --")
            .await
            .unwrap();
        let read = db.setting("name").await.unwrap();
        assert_eq!(read.as_deref(), Some("'; drop table bh_setting; --"));
        db.set_setting("name", "").await.unwrap();
        assert_eq!(db.setting("name").await.unwrap().as_deref(), Some(""));
        assert_eq!(db.setting("other").await.unwrap(), None);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn registrations_are_saved_read_changed_and_removed() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        assert!(db.registrations().await.unwrap().is_empty());
        let mut second = registration(&db, "rec-02.vms.example", "ab").await;
        let first = registration(&db, "rec-01.vms.example", "cd").await;
        assert_ne!(first.id, second.id);
        assert_eq!(db.registration(&first.id).await.unwrap(), None);
        db.save_registration(&second).await.unwrap();
        db.save_registration(&first).await.unwrap();
        let all = db.registrations().await.unwrap();
        assert_eq!(all, [first.clone(), second.clone()]);

        let old = second.fingerprint.clone();
        second.state = RegistrationState::Accepted;
        second.role = RecordingRole::Failover;
        second.address = "[2001:db8::7]:9443".to_owned();
        second.version = "0.2.0".to_owned();
        second.fingerprint = Fingerprint::parse(&"ef".repeat(32)).unwrap();
        db.save_registration(&second).await.unwrap();
        let read = db.registration(&second.id).await.unwrap();
        assert_eq!(read.as_ref(), Some(&second));
        let read = db.registration_by_fingerprint(&second.fingerprint).await;
        assert_eq!(read.unwrap().as_ref(), Some(&second));
        assert_eq!(db.registration_by_fingerprint(&old).await.unwrap(), None);

        assert!(db.remove_registration(&second.id).await.unwrap());
        assert!(!db.remove_registration(&second.id).await.unwrap());
        assert_eq!(db.registrations().await.unwrap(), [first]);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn two_servers_never_share_a_fingerprint() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let one = registration(&db, "rec-01.vms.example", "ab").await;
        let other = registration(&db, "rec-02.vms.example", "ab").await;
        db.save_registration(&one).await.unwrap();
        let error = db.save_registration(&other).await.unwrap_err();
        assert!(matches!(error, DbError::Duplicate { .. }), "{error}");
        assert_eq!(db.registrations().await.unwrap(), [one]);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_stored_value_that_is_not_valid_is_an_error() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let one = registration(&db, "rec-01.vms.example", "ab").await;
        db.save_registration(&one).await.unwrap();
        let admin = plain(&options).await;
        admin
            .batch_execute("update bh_registration set state = 'lost'")
            .await
            .unwrap();
        let error = db.registration(&one.id).await.unwrap_err();
        assert!(matches!(error, DbError::BadValue { .. }), "{error}");
        assert!(error.to_string().contains(one.id.as_str()), "{error}");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_wrong_password_and_a_missing_database_are_told_apart() {
    let mut options = server();
    options.password = "not-the-password".to_owned();
    let error = Db::connect(options.clone()).await.err().unwrap();
    let user = options.user.clone();
    assert_eq!(error, DbError::WrongLogin { user });
    assert!(!error.to_string().contains("not-the-password"), "{error}");

    let mut options = server();
    options.name = unique();
    let error = Db::connect(options.clone()).await.err().unwrap();
    assert_eq!(error, DbError::NoDatabase { name: options.name });
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn an_ended_connection_is_opened_again() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        db.set_setting("name", "before").await.unwrap();
        let admin = plain(&options).await;
        for _ in 0..3 {
            end_connections(&admin, &options.name).await;
            let read = db.clone().setting("name").await.unwrap();
            assert_eq!(read.as_deref(), Some("before"));
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_query_whose_connection_ends_runs_once_more() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let admin = plain(&options).await;
        let holder = plain(&options).await;
        holder
            .batch_execute("begin; lock table bh_setting")
            .await
            .unwrap();
        let writer = tokio::spawn(async move {
            db.set_setting("name", "after").await?;
            db.setting("name").await
        });
        wait_for_a_blocked_query(&admin, &options.name).await;
        end_connections(&admin, &options.name).await;
        holder.batch_execute("commit").await.unwrap();
        let read = writer.await.unwrap().unwrap();
        assert_eq!(read.as_deref(), Some("after"));
    })
    .await;
}

async fn wait_for_a_blocked_query(admin: &Client, database: &str) {
    for _ in 0..250 {
        let blocked = admin
            .query(
                "select 1 from pg_stat_activity
                 where datname = $1 and application_name = 'blickholm-vms'
                 and wait_event_type = 'Lock'",
                &[&database],
            )
            .await
            .unwrap();
        if !blocked.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the query of the service never waited for the lock");
}

const ADMIN: UserRole = UserRole::Administrator;

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn users_are_created_and_found_by_their_name_in_any_case() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        assert_eq!(db.user_count().await.unwrap(), 0);
        let user = db.create_user("Jörg", "hash one", ADMIN).await.unwrap();
        assert_eq!((user.name.as_str(), user.role), ("Jörg", ADMIN));
        assert_eq!(db.user_count().await.unwrap(), 1);
        let found = db.user_login("JÖRG").await.unwrap();
        assert_eq!(found, Some((user.clone(), "hash one".to_owned())));
        assert_eq!(db.user_login("other").await.unwrap(), None);

        let taken = db.create_user("jörg", "hash two", ADMIN).await.unwrap_err();
        assert!(matches!(taken, DbError::Duplicate { .. }), "{taken}");
        // The second run after a lost connection finds what the first one stored.
        let again = db.create_user("Jörg", "hash one", ADMIN).await.unwrap();
        assert_eq!(again, user);
        let other = db.create_user("other", "hash three", ADMIN).await.unwrap();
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
                let made = db.create_first_user(&name, &hash, ADMIN).await.unwrap();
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
        let again = one.create_first_user(&name, &hash, ADMIN).await.unwrap();
        assert_eq!(again, Some(user));
        let late = one.create_first_user("late", "hash late", ADMIN).await;
        assert_eq!(late.unwrap(), None);
        one.create_user("second", "hash second", ADMIN)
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
        let user = db.create_user("one", "hash", ADMIN).await.unwrap();
        for token in ["used", "ended", "old"] {
            db.create_session(token, user.id, 3600).await.unwrap();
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
