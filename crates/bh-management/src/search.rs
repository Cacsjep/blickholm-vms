//! Looking for devices in the network of a recording server: `device.search`. The recording server
//! looks; here it is asked, and what it found is compared with the devices there are already.

use std::net::Ipv4Addr;
use std::time::Duration;

use bh_action::{Catalogue, CatalogueError, Done, Order};
use bh_devices::Config;
use bh_http::ClientError;
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::device::Device;
use bh_model::error::ApiError;
use bh_model::id::{DeviceId, ServerId};
use bh_node::Node;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use tokio::time::timeout;

use crate::media::{not_visible, reach};
use crate::with;

const USUAL_SECONDS: u64 = 5;
/// What the recording server gets beside the time it looks.
const SPARE: Duration = Duration::from_secs(5);
const MAX_FOUND: usize = 500;
/// Of a list in an entry, and of the errors.
const MAX_ITEMS: usize = 32;
/// In bytes.
const MAX_TEXT: usize = 256;

pub const SEARCH: Action = Action {
    name: "device.search",
    sentence: "Looks for devices, such as cameras, in the network of a recording server, and says \
               which of them are in the system already.",
    inputs: &[Input::optional(
        "seconds",
        Type::Whole {
            least: 1,
            most: 15,
            step: 1,
            unit: "s",
        },
        "How long it waits for answers. None: 5.",
    )],
    gives: Gives::Value,
    // The same as for `device.add`, which it is for.
    right: Right::Configure,
    target: Target::Many(Kind::Server),
    // It stores nothing, but it speaks to a whole network, so the audit log has to name who asked
    // for it, and reading is not written there.
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

#[derive(Deserialize)]
struct Search {
    seconds: Option<u64>,
}

/// The answer of the recording server.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    found: Vec<Found>,
    errors: Vec<ApiError>,
}

/// All of it is text from devices nobody trusts yet.
#[derive(Serialize, Deserialize)]
struct Found {
    driver: String,
    address: String,
    port: Option<u16>,
    services: Option<Vec<String>>,
    name: Option<String>,
    model: Option<String>,
    serial: Option<String>,
    mac: Option<String>,
    about: Option<Vec<String>>,
    how: Option<String>,
}

#[derive(Serialize)]
struct Entry {
    #[serde(flatten)]
    found: Found,
    /// The device of this system that has this address already.
    known: Option<DeviceId>,
}

pub(crate) fn register(
    node: &Node,
    config: &Config,
    catalogue: &mut Catalogue,
) -> Result<(), CatalogueError> {
    catalogue.register(SEARCH, with(&(node.clone(), config.clone()), search))
}

async fn search((node, config): (Node, Config), order: Order<Search>) -> Result<Done, ApiError> {
    let id: ServerId = order.id()?;
    let world = config.world().await?;
    let server = world.server(id.as_str()).ok_or_else(not_visible)?;
    let (address, trust) = reach(server).map_err(|_| not_accepted())?;
    let client = node.client();
    if order.trial {
        let asked = client.get_json::<Json>(address, "/api/info", &trust);
        in_time(SPARE, address, asked).await?;
        return Ok(Done::nothing());
    }
    let seconds = order.inputs.seconds.unwrap_or(USUAL_SECONDS);
    let body = json!({ "seconds": seconds });
    let asked = client.post_json::<_, Answer>(address, "/api/devices/search", &body, &trust);
    let limit = Duration::from_secs(seconds).saturating_add(SPARE);
    let (mut answer, _) = in_time(limit, address, asked).await?;
    answer.found.truncate(MAX_FOUND);
    answer.errors.truncate(MAX_ITEMS);
    let found: Vec<_> = answer
        .found
        .into_iter()
        .map(|one| Entry {
            known: known(world.devices(), &id, &one),
            found: capped(one),
        })
        .collect();
    let count = json!({ "found": found.len() });
    let value = json!({ "found": found, "errors": answer.errors });
    Ok(Done::giving(&value)?.changed(Json::Null, count))
}

/// The client has a limit of its own, which is longer.
async fn in_time<T>(
    limit: Duration,
    address: &str,
    call: impl Future<Output = Result<T, ClientError>>,
) -> Result<T, ApiError> {
    let late = |_| {
        Err(ClientError::TimedOut {
            to: address.to_owned(),
            connected: true,
        })
    };
    let ended = timeout(limit, call).await.unwrap_or_else(late);
    ended.map_err(|why| why.api_error())
}

/// The device at this address, at this recording server rather than at another one. Ports are
/// compared only when both are known.
fn known<'a>(
    devices: impl Iterator<Item = &'a Device>,
    server: &ServerId,
    found: &Found,
) -> Option<DeviceId> {
    // Devices are stored with IPv4 addresses only.
    let address: Ipv4Addr = found.address.trim().parse().ok()?;
    let is_same = |one: &&Device| {
        let ports = one.port.zip(found.port);
        one.address == address && ports.is_none_or(|(one, other)| one.get() == other)
    };
    let same = devices.filter(is_same);
    let first = same.min_by_key(|one| one.server != *server)?;
    Some(first.id.clone())
}

fn capped(mut found: Found) -> Found {
    let texts = [
        &mut found.name,
        &mut found.model,
        &mut found.serial,
        &mut found.mac,
        &mut found.how,
    ];
    texts.into_iter().flatten().for_each(cut);
    // A service is an address, and half of one is worth nothing.
    if let Some(services) = &mut found.services {
        services.truncate(MAX_ITEMS);
    }
    if let Some(about) = &mut found.about {
        about.truncate(MAX_ITEMS);
        about.iter_mut().for_each(cut);
    }
    found
}

fn cut(text: &mut String) {
    text.truncate(text.floor_char_boundary(MAX_TEXT));
}

fn not_accepted() -> ApiError {
    ApiError::new(
        "device.search_not_accepted",
        "No device was looked for, because this recording server does not belong to the system \
         yet: accept the server first.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const THERE: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

    fn found(address: &str, port: Option<u16>) -> Found {
        let found = json!({ "driver": "onvif", "address": address, "port": port });
        serde_json::from_value(found).unwrap()
    }

    #[test]
    fn a_device_is_known_by_its_address() {
        // Each has the id of its server.
        let device = |server: &str, port: Option<u16>| -> Device {
            let device = json!({
                "id": server, "server": server, "name": "Gate", "driver": "onvif",
                "address": "192.0.2.20", "port": port, "login": null, "is_on": true
            });
            serde_json::from_value(device).unwrap()
        };
        let server = ServerId::parse(HERE).unwrap();
        let both = [device(THERE, Some(80)), device(HERE, None)];
        let id = |devices: &[Device], address: &str, port| {
            let id = known(devices.iter(), &server, &found(address, port));
            id.map(String::from)
        };
        assert_eq!(id(&both, "192.0.2.20", Some(80)).as_deref(), Some(HERE));
        let other = &both[..1];
        assert_eq!(id(other, " 192.0.2.20", None).as_deref(), Some(THERE));
        assert_eq!(id(other, "192.0.2.20", Some(80)).as_deref(), Some(THERE));
        assert_eq!(id(other, "192.0.2.20", Some(8080)), None);
        assert_eq!(id(&both, "192.0.2.21", None), None);
        assert_eq!(id(&both, "camera.vms.example", None), None);
    }

    #[test]
    fn what_a_device_says_has_an_upper_end() {
        let mut long = found("192.0.2.20", None);
        assert!(long.services.is_none(), "it may be left out");
        // Two bytes each, so the limit lies between two characters only without the first one.
        long.name = Some(format!("a{}", "é".repeat(200)));
        long.about = Some(vec!["x".repeat(300); 40]);
        long.services = Some(vec!["http://192.0.2.20/".to_owned(); 40]);
        let short = capped(long);
        assert_eq!(short.name.unwrap().len(), MAX_TEXT - 1);
        let about = short.about.unwrap();
        assert_eq!((about.len(), about[0].len()), (MAX_ITEMS, MAX_TEXT));
        assert_eq!(short.services.unwrap().len(), MAX_ITEMS);
        assert_eq!(capped(found("192.0.2.20", None)).address, "192.0.2.20");
    }

    #[tokio::test]
    async fn a_recording_server_that_says_nothing_is_not_waited_for() {
        let never = std::future::pending::<Result<(), ClientError>>();
        let late = in_time(Duration::from_millis(10), "192.0.2.7:7444", never).await;
        assert_eq!(late.unwrap_err().code, "client.timed_out");
    }
}
