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
use bh_model::name::DisplayName;
use bh_model::registration::RegistrationState;
use bh_model::server::{Decision, Server};
use bh_model::service::{HostName, RecordingRole};
use tokio_postgres::config::Host;
use tokio_postgres::{Client, Config, NoTls};

#[path = "postgres/access.rs"]
mod access;
#[path = "postgres/config.rs"]
mod config;
#[path = "postgres/devices.rs"]
mod devices;
#[path = "postgres/keys_and_plans.rs"]
mod keys_and_plans;
#[path = "postgres/upgrade.rs"]
mod upgrade;
#[path = "postgres/users.rs"]
mod users;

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

async fn joining(db: &Db, host: &str, byte: &str) -> Server {
    let host_name = HostName::parse(host).unwrap();
    Server {
        id: db.new_server_id().await.unwrap(),
        name: DisplayName::of_host(&host_name),
        host_name,
        role: RecordingRole::Active,
        address: "192.0.2.7:8443".to_owned(),
        version: "0.1.0".to_owned(),
        fingerprint: Fingerprint::parse(&byte.repeat(32)).unwrap(),
        state: RegistrationState::Pending,
        site: None,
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
async fn servers_are_saved_read_changed_and_removed() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        assert!(db.servers().await.unwrap().is_empty());
        let mut second = joining(&db, "rec-02.vms.example", "ab").await;
        let first = joining(&db, "rec-01.vms.example", "cd").await;
        assert_ne!(first.id, second.id);
        assert_eq!(db.server(&first.id).await.unwrap(), None);
        db.save_server(&second).await.unwrap();
        db.save_server(&first).await.unwrap();
        let all = db.servers().await.unwrap();
        assert_eq!(all, [first.clone(), second.clone()]);

        let old = second.fingerprint.clone();
        let site = db.sites().await.unwrap().remove(0).id;
        second = second.decided(Decision::Accept { site }).unwrap();
        second.name = DisplayName::parse("Hall 1").unwrap();
        second.role = RecordingRole::Failover;
        second.address = "[2001:db8::7]:9443".to_owned();
        second.version = "0.2.0".to_owned();
        second.fingerprint = Fingerprint::parse(&"ef".repeat(32)).unwrap();
        db.save_server(&second).await.unwrap();
        let read = db.server(&second.id).await.unwrap();
        assert_eq!(read.as_ref(), Some(&second));
        let read = db.server_by_fingerprint(&second.fingerprint).await;
        assert_eq!(read.unwrap().as_ref(), Some(&second));
        assert_eq!(db.server_by_fingerprint(&old).await.unwrap(), None);

        assert!(db.remove_server(&second.id).await.unwrap());
        assert!(!db.remove_server(&second.id).await.unwrap());
        assert_eq!(db.servers().await.unwrap(), [first]);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn two_servers_never_share_a_fingerprint() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let one = joining(&db, "rec-01.vms.example", "ab").await;
        let other = joining(&db, "rec-02.vms.example", "ab").await;
        db.save_server(&one).await.unwrap();
        let error = db.save_server(&other).await.unwrap_err();
        assert!(matches!(error, DbError::Duplicate { .. }), "{error}");
        assert_eq!(db.servers().await.unwrap(), [one]);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_stored_value_that_is_not_valid_is_an_error() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let one = joining(&db, "rec-01.vms.example", "ab").await;
        db.save_server(&one).await.unwrap();
        let admin = plain(&options).await;
        admin
            .batch_execute("update bh_server set state = 'lost'")
            .await
            .unwrap();
        let error = db.server(&one.id).await.unwrap_err();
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
