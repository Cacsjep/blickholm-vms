//! Looks for cameras in the network of this server, for the page of the management server where a
//! person adds them. Each driver that can search does it in its own way, all at the same time.

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bh_driver::{At, Call, Driver, Found, Function, HowFound, Search};
use bh_http::{Access, Method, Request, Response, Router};
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::wishes::Quiet;

const USUAL_SECONDS: u64 = 5;
const MOST_SECONDS: u64 = 15;
const MOST_FOUND: usize = 500;
/// Of all texts together, so that the answer is one the management server takes, also when
/// somebody in the network sends nonsense.
const MOST_BYTES: usize = 400 * 1024;
/// Of one text, in characters.
const MOST_TEXT: usize = 300;
/// Texts in one list.
const MOST_TEXTS: usize = 32;
/// A driver ends by itself at its limit; one that does not is ended after this.
const SPARE: Duration = Duration::from_secs(2);

#[derive(Debug, Deserialize)]
struct Asked {
    #[serde(default = "usual_seconds")]
    seconds: u64,
}

fn usual_seconds() -> u64 {
    USUAL_SECONDS
}

#[derive(Debug, Default, Serialize)]
struct Answer {
    found: Vec<Told>,
    /// Why a driver could not search. The others did.
    errors: Vec<ApiError>,
    #[serde(skip)]
    bytes: usize,
}

/// A device that answered. The texts are its own and nothing proves them.
#[derive(Debug, Serialize)]
struct Told {
    driver: String,
    address: String,
    /// `None`: the usual one.
    port: Option<u16>,
    services: Vec<String>,
    name: Option<String>,
    model: Option<String>,
    serial: Option<String>,
    mac: Option<String>,
    about: Vec<String>,
    how: &'static str,
}

/// The server that searches.
pub struct Place {
    /// Whether a caller with this certificate is the management server of this one.
    pub is_ours: Box<dyn Fn(&Fingerprint) -> bool + Send + Sync>,
    /// Its name, which can change while it runs.
    pub name: Box<dyn Fn() -> String + Send + Sync>,
    /// Where its log is found.
    pub log: String,
}

struct Searcher {
    place: Place,
    drivers: Vec<Arc<dyn Driver>>,
    /// Held while one search runs.
    turn: tokio::sync::Mutex<()>,
}

/// Adds the route.
pub fn add(router: &mut Router, place: Place, drivers: Vec<Arc<dyn Driver>>) {
    let searcher = Arc::new(Searcher {
        place,
        drivers,
        turn: tokio::sync::Mutex::new(()),
    });
    router.route(
        Method::Post,
        "/api/devices/search",
        Access::Peer,
        "Looks for cameras in the network of this server.",
        move |request| answer(searcher.clone(), request),
    );
}

/// When the caller goes away the search ends with it.
async fn answer(this: Arc<Searcher>, request: Request) -> Result<Response, Response> {
    let shown = request.caller().fingerprint();
    if !shown.is_some_and(|shown| (this.place.is_ours)(shown)) {
        return Err(Response::from_error(403, not_ours()));
    }
    let Asked { seconds } = request.json()?;
    if !(1..=MOST_SECONDS).contains(&seconds) {
        return Err(Response::from_error(400, bad_seconds(seconds)));
    }
    let Ok(_turn) = this.turn.try_lock() else {
        return Err(Response::from_error(409, is_running()));
    };
    let answer = this.search(Duration::from_secs(seconds)).await;
    Ok(Response::json(&answer))
}

impl Searcher {
    async fn search(&self, limit: Duration) -> Answer {
        let answer = Arc::new(Mutex::new(Answer::default()));
        // Dropping it ends the tasks.
        let mut tasks = JoinSet::new();
        for driver in &self.drivers {
            let about = driver.about();
            if about.can.contains(&Function::Discovery) {
                let at = At {
                    server: (self.place.name)(),
                    driver: about.id.to_owned(),
                    address: "its network".to_owned(),
                    device: None,
                    log: self.place.log.clone(),
                };
                tasks.spawn(ask(driver.clone(), at, limit, answer.clone()));
            }
        }
        while let Some(done) = tasks.join_next().await {
            if let Err(why) = done {
                bh_log::error!("A search for cameras failed: {why}");
                lock(&answer).errors.push(failed());
            }
        }
        std::mem::take(&mut *lock(&answer))
    }
}

async fn ask(driver: Arc<dyn Driver>, at: At, limit: Duration, answer: Arc<Mutex<Answer>>) {
    let found = |one: Found| lock(&answer).take(&at.driver, one);
    let call = Call {
        at: &at,
        limit,
        report: &Quiet,
    };
    // The system chooses the network.
    let own = Ipv4Addr::UNSPECIFIED;
    let searching = driver.discover(call, Search::Network { own }, &found);
    match timeout(limit.saturating_add(SPARE), searching).await {
        Ok(Ok(())) => {}
        Ok(Err(why)) => {
            bh_log::warn!("{why}");
            lock(&answer).errors.push(why.api_error());
        }
        // What it found until then counts.
        Err(_) => bh_log::warn!("The driver {} did not end its search in time.", at.driver),
    }
}

impl Answer {
    fn take(&mut self, driver: &str, one: Found) {
        if self.found.len() >= MOST_FOUND {
            return;
        }
        let told = Told::new(driver, one);
        let bytes = self.bytes.saturating_add(told.bytes());
        if bytes <= MOST_BYTES {
            self.bytes = bytes;
            self.found.push(told);
        }
    }
}

impl Told {
    fn new(driver: &str, one: Found) -> Self {
        let texts = |all: Vec<String>| {
            let all = all.iter().take(MOST_TEXTS);
            all.map(|text| clean(text)).collect()
        };
        let text = |text: Option<String>| text.map(|text| clean(&text));
        Self {
            driver: driver.to_owned(),
            address: clean(&one.address),
            port: one.port,
            services: texts(one.services),
            name: text(one.name),
            model: text(one.model),
            serial: text(one.serial),
            mac: text(one.mac),
            about: texts(one.about),
            how: match one.how {
                HowFound::WsDiscovery => "ws_discovery",
                HowFound::Mdns => "mdns",
                HowFound::Range => "range",
            },
        }
    }

    fn bytes(&self) -> usize {
        let single = [&self.name, &self.model, &self.serial, &self.mac];
        let single = single.into_iter().flatten();
        let lists = self.services.iter().chain(&self.about);
        single.chain(lists).map(String::len).sum()
    }
}

/// Without control characters, and not longer than anybody reads.
fn clean(text: &str) -> String {
    let text = text.chars().filter(|one| !one.is_control());
    bh_log::scrub(&text.take(MOST_TEXT).collect::<String>())
}

fn lock(answer: &Mutex<Answer>) -> std::sync::MutexGuard<'_, Answer> {
    answer.lock().unwrap_or_else(PoisonError::into_inner)
}

fn not_ours() -> ApiError {
    ApiError::new(
        "devices.not_accepted",
        "This recording server searches for cameras only for the management server it belongs to: \
         look in its tray app which one that is.",
    )
}

fn bad_seconds(seconds: u64) -> ApiError {
    let sentence = format!(
        "Nothing was searched, because {seconds} seconds are not possible: choose 1 to \
         {MOST_SECONDS} seconds."
    );
    ApiError::new("devices.search_seconds", sentence)
        .with("seconds", seconds.to_string())
        .with("most", MOST_SECONDS.to_string())
}

fn is_running() -> ApiError {
    ApiError::new(
        "devices.search_running",
        "Nothing was searched, because this recording server is searching for somebody else at \
         the moment: try again in some seconds.",
    )
}

fn failed() -> ApiError {
    ApiError::new(
        "devices.search_failed",
        "A part of the search ended by a mistake of ours, so cameras can be missing: search again, \
         or type the address of the camera.",
    )
}

#[cfg(test)]
mod tests;
