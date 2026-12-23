//! The features against a real Postgres, with its address in `BH_TEST_DB` as
//! `postgres://user:password@host:port/database`. The user may create databases, and the server
//! asks for the password. Every test makes a database for itself and drops it.

// The exception for tests in clippy.toml does not reach the helpers of a file in tests/.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "postgres/devices.rs"]
mod devices;
#[path = "postgres/mcp.rs"]
mod mcp;
#[path = "postgres/page.rs"]
mod page;
#[path = "postgres/plan_viewers.rs"]
mod plan_viewers;
#[path = "postgres/search.rs"]
mod search;
#[path = "../src/testing.rs"]
mod testing;

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use bh_db::{ConnectOptions, Db};
use bh_http::ClientError;
use bh_management::database::{self, DatabaseChange};
use bh_management::registration::{accept, accepted, ask, decide, remove};
use bh_management::session::Limits;
use bh_management::system::SystemView;
use bh_model::fingerprint::Fingerprint;
use bh_model::registration::{RegistrationRequest, RegistrationState};
use bh_model::server::{Decision, Server};
use bh_model::service::{HostName, RecordingRole, ServiceKind};
use bh_node::{Node, PartState, Service};
use bh_tls::Trust;
use serde_json::{Value, json};
use testing::{Browser, Folder, Running, code_of, open, part, refused, until};
use tokio_postgres::config::Host;
use tokio_postgres::{Client, Config, NoTls};

fn server() -> bh_config::Database {
    let address = std::env::var("BH_TEST_DB").expect("BH_TEST_DB must be set");
    let config: Config = address.parse().expect("BH_TEST_DB must be an address");
    let host = match config.get_hosts().first().expect("a host in BH_TEST_DB") {
        Host::Tcp(host) => host.clone(),
        #[cfg(unix)]
        Host::Unix(folder) => folder.to_str().unwrap().to_owned(),
    };
    let password = config.get_password().unwrap_or_default().to_vec();
    bh_config::Database {
        host,
        port: config.get_ports().first().copied().unwrap_or(5432),
        name: config.get_dbname().unwrap_or("postgres").to_owned(),
        user: config.get_user().expect("a user in BH_TEST_DB").to_owned(),
        password: String::from_utf8(password).unwrap(),
    }
}

async fn plain(settings: &bh_config::Database) -> Client {
    let mut config = Config::new();
    config
        .host(settings.host.as_str())
        .port(settings.port)
        .dbname(settings.name.as_str())
        .user(settings.user.as_str())
        .password(&settings.password);
    let (client, connection) = config.connect(NoTls).await.unwrap();
    tokio::spawn(connection);
    client
}

/// Differs for every test and every run at the same time.
fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    format!(
        "bh_test_management_{}_{}_{}",
        now.as_millis(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Runs `test` with a new, empty database, which is dropped also when the test fails.
async fn with_database<F, T>(test: F)
where
    F: FnOnce(bh_config::Database) -> T,
    T: Future<Output = ()> + Send + 'static,
{
    let mut settings = server();
    let admin = plain(&settings).await;
    settings.name = unique();
    let name = settings.name.clone();
    // A name cannot be a parameter; this one is made above.
    let create = format!("create database {name}");
    admin.batch_execute(&create).await.unwrap();
    let outcome = tokio::spawn(test(settings)).await;
    let drop = format!("drop database {name} with (force)");
    admin.batch_execute(&drop).await.unwrap();
    if let Err(failed) = outcome {
        std::panic::resume_unwind(failed.into_panic());
    }
}

async fn connect(settings: &bh_config::Database) -> Db {
    Db::connect(ConnectOptions {
        host: settings.host.clone(),
        port: settings.port,
        name: settings.name.clone(),
        user: settings.user.clone(),
        password: settings.password.clone(),
    })
    .await
    .unwrap_or_else(|why| panic!("{why}"))
}

async fn ready(node: &Node) {
    until(|| part(node, "database") == Some(PartState::Ok)).await;
}

fn request(name: &str, version: &str) -> RegistrationRequest {
    RegistrationRequest::new(
        HostName::parse(name).unwrap(),
        RecordingRole::Active,
        "192.0.2.7:7444".to_owned(),
        version.to_owned(),
    )
    .unwrap()
}

/// A recording server that talks to the management server under test.
struct Peer {
    node: Node,
    address: String,
    _folder: Folder,
}

impl Peer {
    fn new(running: &Running) -> Self {
        let folder = Folder::new();
        Self {
            node: open(ServiceKind::Recording, &folder),
            address: running.address.clone(),
            _folder: folder,
        }
    }

    async fn ask(&self, request: &RegistrationRequest) -> Server {
        let (path, trust) = ("/api/registrations", Trust::FirstContact);
        let client = self.node.client();
        let answer = client
            .post_json::<_, Server>(&self.address, path, request, &trust)
            .await;
        answer.unwrap().0
    }

    async fn get(&self, path: &str) -> Result<Server, ClientError> {
        let client = self.node.client();
        let (registration, _) = client
            .get_json::<Server>(&self.address, path, &Trust::FirstContact)
            .await?;
        Ok(registration)
    }
}

/// The results of an action, one for each target.
async fn results(browser: &mut Browser, name: &str, body: Value) -> Vec<Value> {
    let path = format!("/api/do/{name}");
    let answer = browser.call("POST", &path, Some(&body)).await;
    assert_eq!(answer.status, 200);
    let mut answer: Value = answer.json();
    serde_json::from_value(answer["results"].take()).unwrap()
}

/// The only result of an action.
async fn result(browser: &mut Browser, name: &str, body: Value) -> Value {
    let mut all = results(browser, name, body).await;
    assert_eq!(all.len(), 1);
    all.remove(0)
}

fn on(server: &Server) -> Value {
    json!({ "targets": { "ids": [server.id] } })
}

async fn show(browser: &mut Browser) -> SystemView {
    let mut shown = result(browser, "system.show", json!({})).await;
    assert_eq!(shown["state"], "done");
    // Without an error the field is left out.
    assert!(shown["value"].get("servers_error").is_none());
    serde_json::from_value(shown["value"].take()).unwrap()
}

/// Accepts or refuses, and gives back the server as it is then.
async fn decided(browser: &mut Browser, of: &Server, name: &str) -> Server {
    let mut done = result(browser, name, on(of)).await;
    assert_eq!(done["state"], "done");
    assert_eq!(done["target"], of.id.as_str());
    assert!(done.get("before").is_none(), "only a trial shows it");
    serde_json::from_value(done["thing"].take()).unwrap()
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_recording_server_joins_and_is_taken_away_again() {
    with_database(|settings| async move {
        let running = page::start(settings, Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let own = "/api/registrations/self";
        let guarded = "/api/servers/self";

        let (status, error) = refused(peer.get(own).await);
        assert_eq!((status, error.code.as_str()), (404, "registration.unknown"));
        let (status, error) = refused(peer.get(guarded).await);
        assert_eq!(status, 403);
        assert_eq!(error.code, "registration.not_accepted");
        assert_eq!(error.values["state"], "unknown");

        let first = peer.ask(&request("rec-01.vms.example", "0.1.0")).await;
        assert_eq!(first.state, RegistrationState::Pending);
        assert_eq!(first.fingerprint, peer.node.fingerprint());
        // Where the request came from, not the 192.0.2.7 that the server said.
        assert_eq!(first.address, "127.0.0.1:7444");
        let again = peer.ask(&request("rec-01.vms.example", "0.1.0")).await;
        assert_eq!(again, first);
        assert_eq!(peer.get(own).await.unwrap(), first);
        let (_, error) = refused(peer.get(guarded).await);
        assert_eq!(error.values["state"], "pending");

        let accepted = decided(&mut browser, &first, "server.accept").await;
        assert_eq!(accepted.state, RegistrationState::Accepted);
        assert!(accepted.site.is_some());
        let server = peer.get(guarded).await.unwrap();
        assert_eq!(server.state, RegistrationState::Accepted);
        let newer = peer.ask(&request("rec-02.vms.example", "0.2.0")).await;
        assert_eq!((&newer.id, newer.version.as_str()), (&first.id, "0.2.0"));
        assert_eq!(newer.state, RegistrationState::Accepted);
        // People know it under the name it had; only its host name follows.
        assert_eq!((&newer.name, &newer.site), (&first.name, &accepted.site));
        assert_eq!(newer.host_name.as_str(), "rec-02.vms.example");
        let system = show(&mut browser).await;
        assert_eq!((system.servers, system.servers_error), (vec![newer], None));

        let rejected = decided(&mut browser, &first, "server.refuse").await;
        assert_eq!(rejected.state, RegistrationState::Rejected);
        assert_eq!(rejected.site, None);
        let (status, error) = refused(peer.get(guarded).await);
        assert_eq!((status, error.values["state"].as_str()), (403, "rejected"));

        let done = result(&mut browser, "server.remove", on(&first)).await;
        assert_eq!(done, json!({ "target": first.id, "state": "done" }));
        assert_eq!(refused(peer.get(own).await).0, 404);
        let again = result(&mut browser, "server.remove", on(&first)).await;
        assert_eq!(again["state"], "failed");
        assert_eq!(again["error"]["code"], "targets.not_found");
        let body = json!({ "targets": { "ids": ["x"] } });
        let path = "/api/do/server.remove";
        let wrong = browser.call("POST", path, Some(&body)).await;
        assert_eq!(wrong.refusal(), (400, "targets.id_invalid".to_owned()));
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn steps_that_make_no_sense_are_refused() {
    with_database(|settings| async move {
        let db = connect(&settings).await;
        db.migrate().await.unwrap();
        let shown = Fingerprint::parse(&"ab".repeat(32)).unwrap();
        let wanted = request("rec-01.vms.example", "0.1.0");
        let id = ask(&db, &shown, &wanted, 1).await.unwrap().server.id;

        accept(&db, &id, None, "admin", false).await.unwrap();
        assert!(accepted(&db, &shown).await.is_ok());
        let twice = accept(&db, &id, None, "admin", false).await.unwrap_err();
        assert_eq!(twice.code, "registration.already_in_state");

        remove(&db, &id, "admin", false).await.unwrap();
        for gone in [
            remove(&db, &id, "admin", false).await.unwrap_err(),
            decide(&db, &id, Decision::Reject, "admin", false)
                .await
                .unwrap_err(),
        ] {
            assert_eq!(gone.code, "registration.not_found");
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_trial_says_what_would_change_and_changes_nothing() {
    with_database(|settings| async move {
        let running = page::start(settings.clone(), Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let asked = peer.ask(&request("rec-01.vms.example", "0.1.0")).await;
        for (name, after) in [
            ("server.accept", json!("accepted")),
            ("server.refuse", json!("rejected")),
            ("server.remove", Value::Null),
        ] {
            let mut body = on(&asked);
            body["try"] = json!(true);
            let tried = result(&mut browser, name, body).await;
            assert_eq!(tried["state"], "done", "{name}");
            assert_eq!(tried["before"], json!(asked), "{name}");
            assert_eq!(tried["after"]["state"], after, "{name}");
            let servers = show(&mut browser).await.servers;
            assert_eq!(servers, std::slice::from_ref(&asked), "{name}");
        }
        decided(&mut browser, &asked, "server.refuse").await;

        // The newest first, and nothing about the reading in between.
        let lines = connect(&settings).await.audit(None).await.unwrap();
        let entries = lines.iter().map(|line| &line.entry);
        let found: Vec<_> = entries
            .map(|one| (one.action.as_str(), one.trial))
            .collect();
        let expected = [
            ("server.refuse", false),
            ("server.remove", true),
            ("server.refuse", true),
            ("server.accept", true),
        ];
        assert_eq!(found, expected);
        let newest = &lines[0].entry;
        assert_eq!(newest.who, "admin");
        assert_eq!(newest.from.as_deref(), Some("127.0.0.1"));
        assert_eq!(newest.target.as_ref().unwrap().id, asked.id.as_str());
        assert_eq!(json!(newest.before), json!(asked));
        assert_eq!(json!(newest.after)["state"], "rejected");
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn with_several_sites_accepting_needs_the_site() {
    with_database(|settings| async move {
        let running = page::start(settings.clone(), Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let asked = peer.ask(&request("rec-01.vms.example", "0.1.0")).await;
        let second = "insert into bh_site (name) values ('Second site')";
        plain(&settings).await.batch_execute(second).await.unwrap();

        let failed = result(&mut browser, "server.accept", on(&asked)).await;
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["error"]["code"], "registration.site_needed");

        // The page offers the sites that the system shows.
        let sites = show(&mut browser).await.sites;
        assert_eq!(sites, connect(&settings).await.sites().await.unwrap());
        assert_eq!(sites.len(), 2);
        let site = sites
            .iter()
            .find(|site| site.name.as_str() == "Second site");
        let site = site.unwrap().id.clone();
        let mut body = on(&asked);
        body["with"] = json!({ "site": site });
        let done = result(&mut browser, "server.accept", body).await;
        assert_eq!(done["thing"]["site"], site.as_str());

        // The server is found by where it lies now.
        let there = json!({ "targets": { "where": { "site": site } } });
        let done = result(&mut browser, "server.refuse", there.clone()).await;
        assert_eq!(done["target"], asked.id.as_str());
        assert!(
            results(&mut browser, "server.refuse", there)
                .await
                .is_empty()
        );
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn pending_registrations_have_an_upper_end() {
    with_database(|settings| async move {
        let db = connect(&settings).await;
        db.migrate().await.unwrap();
        let shown = |pair: &str| Fingerprint::parse(&pair.repeat(32)).unwrap();
        let wanted = request("rec-01.vms.example", "0.1.0");
        let first = ask(&db, &shown("aa"), &wanted, 2).await.unwrap();
        assert!(first.is_new);
        assert!(ask(&db, &shown("bb"), &wanted, 2).await.unwrap().is_new);

        let refusal = ask(&db, &shown("cc"), &wanted, 2).await.unwrap_err();
        assert_eq!(refusal.status(), 429);
        assert_eq!(code_of(&refusal), "registration.too_many_pending");
        // Who is known is still answered.
        assert!(!ask(&db, &shown("bb"), &wanted, 2).await.unwrap().is_new);

        let id = first.server.id;
        accept(&db, &id, None, "admin", false).await.unwrap();
        assert!(ask(&db, &shown("cc"), &wanted, 2).await.unwrap().is_new);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn the_database_is_exchanged_without_a_restart() {
    with_database(|settings| async move {
        let mut handle = None;
        let running = Running::start(None, |node| {
            let mut service = Service::new();
            handle = Some(database::add(node, &mut service));
            service
        })
        .await;
        let database = handle.unwrap();
        let refusal = database.get().err().unwrap();
        assert_eq!(code_of(&refusal), "database.not_set");
        let good = DatabaseChange {
            host: settings.host.clone(),
            port: i64::from(settings.port),
            name: settings.name.clone(),
            user: settings.user.clone(),
            password: settings.password.clone(),
        };

        let view = database::set(&database, good.clone()).await.unwrap();
        assert_eq!(view.database.unwrap().name, settings.name);
        assert!(!view.restart_needed);
        ready(&running.node).await;
        let db = database.get().ok().unwrap();
        assert!(db.servers().await.unwrap().is_empty());

        let wrong = DatabaseChange {
            password: "not-the-password".to_owned(),
            ..good
        };
        let refusal = database::set(&database, wrong).await.unwrap_err();
        assert_eq!(refusal.status(), 409);
        assert_eq!(code_of(&refusal), "database.wrong_login");
        assert_eq!(running.node.settings().database, Some(settings));
        assert!(database.get().is_ok());

        database::forget(&database).await.unwrap();
        let refusal = database.get().err().unwrap();
        assert_eq!(code_of(&refusal), "database.not_set");
        running.end().await;
    })
    .await;
}
