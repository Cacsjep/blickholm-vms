use std::sync::atomic::{AtomicU32, Ordering};

use bh_driver::{
    About, Answer as Asking, Connected, DriverError, Fault, Known, Probe, Step, Target,
};
use bh_http::ClientError;
use bh_model::error::is_code;
use bh_model::service::ServiceKind;
use bh_node::testing::{self, Folder, Running, soon};
use bh_tls::Trust;
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::*;
use crate::management::Target as Management;

/// What it does when it is asked to search.
#[derive(Clone)]
enum Does {
    /// It never says that it can.
    Nothing,
    Finds(u16),
    IsBlocked,
    Panics,
    /// Until it is told to go on.
    Waits(Arc<Notify>),
}

struct Fake {
    does: Does,
    asked: Arc<AtomicU32>,
}

/// One that says as much as it can.
fn found(port: u16) -> Found {
    Found {
        address: "192.0.2.10".to_owned(),
        port: Some(port),
        services: vec!["http://192.0.2.10/onvif/device_service".to_owned()],
        name: Some("Gate\n North".to_owned()),
        model: Some("M1".to_owned()),
        serial: None,
        mac: None,
        about: vec!["location/city/Example".to_owned()],
        how: HowFound::WsDiscovery,
    }
}

impl Driver for Fake {
    fn about(&self) -> About {
        About {
            id: "fake",
            name: "Fake",
            makers: &[],
            can: match self.does {
                Does::Nothing => &[],
                _ => &[Function::Discovery],
            },
        }
    }

    fn discover<'a>(
        &'a self,
        call: Call<'a>,
        _: Search,
        take: &'a (dyn Fn(Found) + Send + Sync),
    ) -> Asking<'a, ()> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::Relaxed);
            match &self.does {
                Does::Nothing => {}
                Does::Finds(count) => (1..=*count).map(found).for_each(take),
                Does::IsBlocked => {
                    let fault = Fault::DiscoverBlocked {
                        network: call.at.address.clone(),
                        reason: Some("no network".to_owned()),
                    };
                    return Err(DriverError::new(fault, Step::Find, call.at));
                }
                Does::Panics => panic!("as the test wants it"),
                Does::Waits(go) => go.notified().await,
            }
            Ok(())
        })
    }

    fn probe<'a>(&'a self, _: Call<'a>, _: &'a Target) -> Asking<'a, Probe> {
        Box::pin(async { Ok(Probe::No { why: String::new() }) })
    }

    fn connect<'a>(&'a self, call: Call<'a>, _: &'a Target, _: &'a Known) -> Asking<'a, Connected> {
        let why = DriverError::new(Fault::Missing, Step::Find, call.at);
        Box::pin(async move { Err(why) })
    }
}

struct Bench {
    server: Running,
    asks: Node,
    /// How often a driver was asked.
    asked: Arc<AtomicU32>,
    _folder: Folder,
}

impl Bench {
    async fn new(all: &[Does]) -> Self {
        let (asks, folder) = testing::node(ServiceKind::Management);
        let target = Management {
            address: "192.0.2.1:7443".to_owned(),
            fingerprint: asks.fingerprint(),
        };
        let belonging = Belonging::fixed(Some(target), true);
        let asked = Arc::new(AtomicU32::new(0));
        let driver = |does: &Does| {
            let (does, asked) = (does.clone(), asked.clone());
            Arc::new(Fake { does, asked }) as Arc<dyn Driver>
        };
        let drivers = all.iter().map(driver).collect();
        let server = Running::start(move |node| {
            let mut service = Service::new();
            add(node, &belonging, drivers, &mut service);
            service
        })
        .await;
        Self {
            server,
            asks,
            asked,
            _folder: folder,
        }
    }

    async fn ask(&self, by: &Node, body: Value) -> Result<Value, ClientError> {
        let trust = Trust::Pinned(self.server.node.fingerprint());
        let client = by.client();
        let path = "/api/devices/search";
        let asking = client.post_json(&self.server.address, path, &body, &trust);
        soon(asking).await.map(|(answer, _)| answer)
    }
}

#[tokio::test]
async fn what_is_found_and_what_fails_come_together() {
    let all = [Does::Finds(1), Does::IsBlocked, Does::Nothing, Does::Panics];
    let bench = Bench::new(&all).await;
    let answer = bench.ask(&bench.asks, json!({})).await.unwrap();
    let expected = json!([{
        "driver": "fake", "address": "192.0.2.10", "port": 1,
        "services": ["http://192.0.2.10/onvif/device_service"],
        "name": "Gate North", "model": "M1", "serial": null, "mac": null,
        "about": ["location/city/Example"], "how": "ws_discovery",
    }]);
    assert_eq!(answer["found"], expected);
    let errors = answer["errors"].as_array().unwrap();
    let mut codes: Vec<_> = errors.iter().map(|one| one["code"].as_str()).collect();
    codes.sort_unstable();
    let expected = ["devices.search_failed", "driver.discover.blocked"];
    assert_eq!(codes, expected.map(Some));
    // The one that cannot search was not asked.
    assert_eq!(bench.asked.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn one_search_runs_at_a_time() {
    let go = Arc::new(Notify::new());
    let bench = Bench::new(&[Does::Waits(go.clone())]).await;
    let second = async {
        while bench.asked.load(Ordering::Relaxed) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let refused = bench.ask(&bench.asks, json!({"seconds": 1})).await;
        go.notify_one();
        refused.unwrap_err().to_string()
    };
    let first = bench.ask(&bench.asks, json!({"seconds": 15}));
    let (first, second) = soon(async { tokio::join!(first, second) }).await;
    assert_eq!(first.unwrap(), json!({"found": [], "errors": []}));
    assert!(
        second.contains("is searching for somebody else"),
        "{second}"
    );
    go.notify_one();
    assert!(bench.ask(&bench.asks, json!({"seconds": 1})).await.is_ok());
}

#[tokio::test]
async fn only_the_management_server_searches_and_not_for_long() {
    let bench = Bench::new(&[Does::Finds(1)]).await;
    let (stranger, _folder) = testing::node(ServiceKind::Management);
    assert!(bench.ask(&stranger, json!({})).await.is_err());
    for seconds in [0, 16] {
        let body = json!({"seconds": seconds});
        assert!(bench.ask(&bench.asks, body).await.is_err(), "{seconds}");
    }
    assert_eq!(bench.asked.load(Ordering::Relaxed), 0);
}

#[test]
fn an_answer_has_an_upper_end() {
    let mut answer = Answer::default();
    for port in 0..600 {
        answer.take("fake", found(port));
    }
    assert_eq!(answer.found.len(), MOST_FOUND);

    let mut answer = Answer::default();
    for port in 0..500 {
        let about = vec!["x".repeat(1_000); 100];
        answer.take(
            "fake",
            Found {
                about,
                ..found(port)
            },
        );
    }
    assert!(answer.bytes <= MOST_BYTES && !answer.found.is_empty());
    let first = &answer.found[0].about;
    assert_eq!((first.len(), first[0].len()), (MOST_TEXTS, MOST_TEXT));
}

#[test]
fn every_refusal_has_a_code_and_says_what_to_do() {
    for why in [not_ours(), bad_seconds(16), is_running(), failed()] {
        assert!(is_code(&why.code), "{why:?}");
        assert!(
            why.error.ends_with('.') && why.error.contains(':'),
            "{why:?}"
        );
    }
}
