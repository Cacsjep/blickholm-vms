//! What recording servers ask for and say: their part of the configuration with the passwords of
//! their devices, and what became of it. Only an accepted server is answered, and only about
//! what is its own.

use std::num::NonZeroU16;
use std::pin::pin;
use std::time::Duration;

use bh_db::{Db, ServerPart};
use bh_http::{Access, Method, Request, Response, Router};
use bh_model::change::{Applied, ConfigChange, Revision};
use bh_model::choice::Choice;
use bh_model::device::{DeviceSeen, DeviceTree, Sensor, SensorUses, SignInMethod, SignInWay};
use bh_model::error::{ApiError, ModelError};
use bh_model::id::{DeviceId, Kind, SensorId, ServerId, StreamId};
use bh_model::name::DisplayName;
use bh_model::number::{Days, Gigabytes};
use bh_model::server::Server;
use bh_model::storage::{Keep, Storage};
use bh_model::stream::{Profile, Stream, StreamKind, StreamOffer, StreamWish};
use bh_model::text::{DriverKey, StoragePath};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use crate::config::{Config, Password, not_found, save};
use crate::query_error;
use crate::with;

/// Shorter than the 30 s after which the client of a recording server gives up.
const WAIT: Duration = Duration::from_secs(25);
/// Of one device. More than these nobody reads.
const MAX_NOTICES: usize = 20;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const HOUR: Duration = Duration::from_secs(60 * 60);
/// A server that was away for longer is sent everything.
const GONE_DAYS: u16 = 30;
/// What a storage begins with that a recording server made itself.
const FIRST_DAYS: i64 = 30;
const FIRST_RESERVE_GB: i64 = 10;

/// The answer of `GET /api/server/config`. It has no `Debug`, because of the passwords.
#[derive(Serialize)]
struct Handed {
    change: ConfigChange,
    /// Of the devices in `change.put`. One that is not here has no password.
    passwords: Vec<DevicePassword>,
}

#[derive(Serialize)]
struct DevicePassword {
    device: DeviceId,
    password: String,
}

/// The body of `POST /api/server/report`. Each part may be left out.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Report {
    applied: Vec<Applied>,
    seen: Vec<Seen>,
    storages: Vec<FoundStorage>,
}

/// What the driver found at a device.
#[derive(Deserialize)]
struct Seen {
    device: DeviceId,
    #[serde(default)]
    facts: DeviceSeen,
    /// What did not stop the camera, but a technician should know. All there is now.
    #[serde(default)]
    notices: Vec<ApiError>,
    #[serde(default)]
    sensors: Vec<SeenSensor>,
}

#[derive(Deserialize)]
struct SeenSensor {
    /// From 1.
    number: NonZeroU16,
    key: DriverKey,
    name: Option<DisplayName>,
    #[serde(default)]
    streams: Vec<SeenStream>,
}

#[derive(Deserialize)]
struct SeenStream {
    key: DriverKey,
    name: DisplayName,
    #[serde(default)]
    kind: StreamKind,
    profile: Profile,
    #[serde(default)]
    offer: StreamOffer,
}

#[derive(Deserialize)]
struct FoundStorage {
    name: DisplayName,
    path: StoragePath,
}

/// The work that forgets what was removed long ago, until the service stops.
pub async fn daily(config: Config) {
    tokio::select! {
        biased;
        () = (config.stop)() => {}
        () = forget(&config) => {}
    }
}

/// The routes for recording servers.
pub fn add_routes(config: &Config, router: &mut Router) {
    router
        .route(
            Method::Get,
            "/api/server/config",
            Access::Peer,
            "Hands a recording server what changed in its part since a revision, and waits when \
             nothing did.",
            with(config, hand_out),
        )
        .route(
            Method::Post,
            "/api/server/report",
            Access::Peer,
            "Takes what a recording server applied and what it found at its devices.",
            with(config, report),
        );
}

async fn forget(config: &Config) {
    loop {
        let done = match config.db() {
            Ok(db) => db
                .forget_gone(GONE_DAYS)
                .await
                .map_err(|why| query_error(&why)),
            Err(why) => Err(why),
        };
        sleep(if done.is_ok() { DAY } else { HOUR }).await;
    }
}

async fn caller(config: &Config, request: &Request) -> Result<Server, Response> {
    let db = config.db().map_err(unavailable)?;
    (config.admit)(&db, request).await
}

fn unavailable(why: ApiError) -> Response {
    Response::from_error(503, why)
}

/// Only what may go better the next time is worth another try.
fn not_stored(why: ApiError) -> Response {
    let is_passing = ["database.", "change."]
        .iter()
        .any(|one| why.code.starts_with(one));
    Response::from_error(if is_passing { 503 } else { 400 }, why)
}

async fn hand_out(config: Config, request: Request) -> Result<Response, Response> {
    let after = request.query("after").unwrap_or("0");
    let mut after = after.parse().map(Revision).map_err(|_| {
        Response::error(
            400,
            "config.bad_revision",
            "The revision to begin after is not a whole number: ask with the one of the last \
             answer, or with 0 for everything.",
        )
    })?;
    let mut changes = config.changes.watch();
    let mut late = pin!(sleep(WAIT));
    let mut is_last = false;
    loop {
        changes.mark_unchanged();
        // Asked each time: somebody may have refused this server while it waited.
        let server = caller(&config, &request).await?;
        let db = config.db().map_err(unavailable)?;
        let part = db.server_part(&server.id, after).await;
        let part = part.map_err(|why| unavailable(query_error(&why)))?;
        let change = &part.change;
        if is_last || change.full || !change.put.is_empty() || !change.gone.is_empty() {
            return Ok(Response::json(&handed(&config, part)));
        }
        after = change.revision;
        tokio::select! {
            changed = changes.changed() => is_last = changed.is_err(),
            () = &mut late => is_last = true,
            () = (config.stop)() => is_last = true,
        }
    }
}

fn handed(config: &Config, part: ServerPart) -> Handed {
    let mut passwords = Vec::with_capacity(part.passwords.len());
    for (device, sealed) in part.passwords {
        match config.open(&device, &sealed) {
            Ok(password) => passwords.push(DevicePassword { device, password }),
            // The device then fails to sign in, and the page shows that.
            Err(why) => bh_log::error!(
                "The password of the device {} was not handed out: {}",
                device.as_str(),
                why.error
            ),
        }
    }
    Handed {
        change: part.change,
        passwords,
    }
}

async fn report(config: Config, request: Request) -> Result<Response, Response> {
    let server = caller(&config, &request).await?.id;
    let said: Report = request.json()?;
    let config = &config;
    for found in said.storages {
        store_storage(config, &server, found)
            .await
            .map_err(not_stored)?;
    }
    for seen in said.seen {
        store_seen(config, &server, seen)
            .await
            .map_err(not_stored)?;
    }
    let applied = own(config, &server, said.applied)
        .await
        .map_err(unavailable)?;
    if !applied.is_empty() {
        let db = config.db().map_err(unavailable)?;
        let saved = db.save_applied(&server, &applied).await;
        saved.map_err(|why| unavailable(query_error(&why)))?;
    }
    Ok(Response::empty())
}

/// The reports about things of this server. What was removed meanwhile is left out, and so is
/// what never was its own.
async fn own(
    config: &Config,
    server: &ServerId,
    applied: Vec<Applied>,
) -> Result<Vec<Applied>, ApiError> {
    if applied.is_empty() {
        return Ok(applied);
    }
    let world = config.world().await?;
    let rules = config
        .db()?
        .rules()
        .await
        .map_err(|why| query_error(&why))?;
    let is_own = |one: &Applied| match one.kind {
        Kind::Rule => rules.iter().any(|rule| rule.id.as_str() == one.id),
        kind => world
            .home(Kind::Server, server.as_str())
            .is_some_and(|(_, part)| part.has(kind, &one.id)),
    };
    Ok(applied.into_iter().filter(is_own).collect())
}

/// A folder that is known already stays as people set it.
async fn store_storage(
    config: &Config,
    server: &ServerId,
    found: FoundStorage,
) -> Result<(), ApiError> {
    let (db, server) = (config.db()?, server.clone());
    let work = async move {
        let known = db
            .storages(&server)
            .await
            .map_err(|why| query_error(&why))?;
        if known.iter().any(|one| one.path == found.path) {
            return Ok(());
        }
        let broken = |broken: ModelError| broken.api_error();
        let storage = Storage {
            id: db.new_id().await.map_err(|why| query_error(&why))?,
            server,
            name: found.name,
            path: found.path,
            keep: Keep {
                days: Days::new(FIRST_DAYS).map_err(broken)?,
                limit_gb: None,
            },
            reserve_gb: Gigabytes::new(FIRST_RESERVE_GB).map_err(broken)?,
            is_default: false,
        };
        let saved = db.save_storage(&storage).await;
        saved.map_err(|why| query_error(&why))
    };
    config.change(work).await
}

async fn store_seen(config: &Config, server: &ServerId, seen: Seen) -> Result<(), ApiError> {
    let (db, server) = (config.db()?, server.clone());
    let work = async move {
        let tree = db.device(&seen.device).await;
        let tree = tree.map_err(|why| query_error(&why))?;
        // Moved or removed since the driver looked at it.
        let Some(mut tree) = tree.filter(|tree| tree.device.server == server) else {
            bh_log::info!("{}", not_found(&seen.device).error);
            return Ok(());
        };
        let before = tree.clone();
        let offers = merge(&db, &mut tree, seen.sensors).await?;
        if tree != before {
            tree.check().map_err(|broken| broken.api_error())?;
            save(&db, &tree, &Password::Keep).await?;
        }
        let facts = remembering(&before.device.seen, seen.facts);
        let facts = with_notices(facts, seen.notices);
        let saved = db.save_seen(&tree.device.id, &facts, &offers).await;
        saved.map_err(|why| query_error(&why))
    };
    config.change(work).await
}

/// The certificate of the first contact stays, and so does the way to sign in unless the new one
/// is as strong: only a person may take that back (`device.trust`).
fn remembering(known: &DeviceSeen, mut facts: DeviceSeen) -> DeviceSeen {
    if known.certificate.is_some() {
        facts.certificate.clone_from(&known.certificate);
    }
    facts.way = match (known.way, facts.way) {
        (Some(known), Some(now)) if is_as_strong(now, known) => Some(now),
        (known, now) => known.or(now),
    };
    facts
}

fn is_as_strong(now: SignInWay, known: SignInWay) -> bool {
    // As the drivers order them.
    let rank = |way: SignInWay| match way.method {
        SignInMethod::None => 0,
        SignInMethod::Basic => 1,
        SignInMethod::OnvifToken => 2,
        SignInMethod::Digest => 3,
    };
    now.encrypted >= known.encrypted && rank(now) >= rank(known)
}

/// The notices are kept with the facts, and those of the report before are gone.
fn with_notices(mut facts: DeviceSeen, mut notices: Vec<ApiError>) -> DeviceSeen {
    notices.truncate(MAX_NOTICES);
    facts.notices = notices;
    facts
}

/// Adds the cameras and streams that are not known yet, and gives back what each stream offers.
/// What the driver does not name this time stays: people have made choices for it.
async fn merge(
    db: &Db,
    tree: &mut DeviceTree,
    seen: Vec<SeenSensor>,
) -> Result<Vec<(StreamId, StreamOffer)>, ApiError> {
    let is_single = seen.len() == 1;
    let mut offers = Vec::new();
    for found in seen {
        // The key says more than the number, which may have moved.
        let mut all = tree.sensors.iter();
        let at = all.position(|one| one.key == found.key);
        let mut all = tree.sensors.iter();
        let at = at.or_else(|| all.position(|one| one.number == found.number));
        let known = at.and_then(|at| tree.sensors.get_mut(at));
        let sensor: SensorId = if let Some(known) = known {
            known.key = found.key;
            known.id.clone()
        } else {
            let id: SensorId = db.new_id().await.map_err(|why| query_error(&why))?;
            let usual = || usual_name(&tree.device.name, found.number.get(), is_single);
            tree.sensors.push(Sensor {
                id: id.clone(),
                device: tree.device.id.clone(),
                number: found.number,
                key: found.key,
                name: found.name.unwrap_or_else(usual),
                is_on: true,
                storage: Choice::Automatic,
                uses: SensorUses::default(),
            });
            id
        };
        for stream in found.streams {
            let mut known = tree.streams.iter_mut();
            let known = known.find(|one| one.sensor == sensor && one.key == stream.key);
            if let Some(known) = known {
                if known.kind != stream.kind {
                    known.kind = stream.kind;
                    // Wishes are for video only.
                    known.wish = StreamWish::default();
                }
                offers.push((known.id.clone(), stream.offer));
                continue;
            }
            let id: StreamId = db.new_id().await.map_err(|why| query_error(&why))?;
            offers.push((id.clone(), stream.offer));
            tree.streams.push(Stream {
                id,
                sensor: sensor.clone(),
                key: stream.key,
                name: stream.name,
                kind: stream.kind,
                profile: stream.profile,
                wish: StreamWish::default(),
                always_runs: false,
                offer: stream.offer,
            });
        }
    }
    Ok(offers)
}

/// The only camera of a device is called like the device.
fn usual_name(device: &DisplayName, number: u16, is_single: bool) -> DisplayName {
    if is_single {
        return device.clone();
    }
    let start: String = device.as_str().chars().take(56).collect();
    DisplayName::parse(&format!("{start} {number}")).unwrap_or_else(|_| device.clone())
}

#[cfg(test)]
mod tests {
    use bh_model::fingerprint::Fingerprint;

    use super::*;

    #[test]
    fn a_camera_is_called_like_its_device() {
        let device = DisplayName::parse(&"é".repeat(64)).unwrap();
        assert_eq!(usual_name(&device, 1, true), device);
        let second = usual_name(&device, 2, false);
        assert!(second.as_str().ends_with(" 2"), "{second:?}");
    }

    #[test]
    fn what_was_trusted_first_is_never_replaced_by_a_report() {
        let seen = |pair: &str, encrypted, method| DeviceSeen {
            certificate: Fingerprint::parse(&pair.repeat(32)).ok(),
            way: Some(SignInWay { encrypted, method }),
            ..DeviceSeen::default()
        };
        let first = seen("ab", true, SignInMethod::OnvifToken);
        assert_eq!(remembering(&DeviceSeen::default(), first.clone()), first);
        for weaker in [
            seen("cd", false, SignInMethod::Digest),
            seen("cd", true, SignInMethod::Basic),
            DeviceSeen::default(),
        ] {
            assert_eq!(remembering(&first, weaker), first);
        }
        let stronger = remembering(&first, seen("cd", true, SignInMethod::Digest));
        assert_eq!(stronger, seen("ab", true, SignInMethod::Digest));
    }

    #[test]
    fn the_first_notices_of_a_report_are_kept() {
        let notices = |count| vec![ApiError::new("a.b", "No."); count];
        let kept = with_notices(DeviceSeen::default(), notices(MAX_NOTICES + 1));
        assert_eq!(kept.notices, notices(MAX_NOTICES));
        assert!(with_notices(kept, Vec::new()).notices.is_empty());
    }

    #[test]
    fn what_a_server_says_may_leave_out_what_it_does_not_know() {
        let id = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let said: Report = serde_json::from_value(serde_json::json!({
            "seen": [{ "device": id, "sensors": [{
                "number": 1, "key": "v1",
                "streams": [{ "key": "p1", "name": "Large", "profile": "camera" }]
            }] }]
        }))
        .unwrap();
        assert!(said.applied.is_empty() && said.storages.is_empty());
        assert_eq!(said.seen[0].facts, DeviceSeen::default());
        assert!(
            serde_json::from_str::<Report>("{}")
                .unwrap()
                .seen
                .is_empty()
        );
    }
}
