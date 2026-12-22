//! Adding, changing and removing devices. What a device has inside is not known here: its
//! recording server finds that out and reports it (`supply.rs`).

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::num::NonZeroU16;
use std::sync::Arc;

use bh_action::{Catalogue, CatalogueError, Done, Order};
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type, Value};
use bh_model::device::{Device, DeviceSeen, DeviceTree};
use bh_model::error::ApiError;
use bh_model::id::{DeviceId, ServerId};
use bh_model::name::DisplayName;
use bh_model::registration::RegistrationState;
use bh_model::text::{DriverKey, LoginName, Secret, Word};
use serde::Deserialize;
use serde_json::Value as Json;

use crate::config::{Config, Password, json, not_found, save};
use crate::query_error;
use crate::settings;
use crate::with;

const RTSP: &str = "rtsp";
const ADDRESS: Type = Type::Text { longest: 15 };
const LOGIN: Type = Type::Text { longest: 128 };
const PASSWORD: Type = Type::Secret { longest: 256 };
const NAME: Type = Type::Text { longest: 64 };
const PATH: Type = Type::Text { longest: 256 };
const PORT: Type = Type::Whole {
    least: 0,
    most: 65535,
    step: 1,
    unit: "",
};

pub const ADD: Action = Action {
    name: "device.add",
    sentence: "Adds a device, such as a camera, to a recording server, which then connects to it.",
    inputs: &[
        Input::needed(
            "driver",
            Type::Choice(&["onvif", RTSP]),
            "How the device is spoken to.",
        ),
        Input::needed("address", ADDRESS, "Its IPv4 address."),
        Input::optional("port", PORT, "Its port. 0 or none: the usual ones."),
        Input::optional("login", LOGIN, "The user name at the device."),
        Input::optional("password", PASSWORD, "The password of that user."),
        Input::optional("name", NAME, "What people call it. None: its address."),
        Input::optional(
            "path",
            PATH,
            "The path of the RTSP address, for the driver rtsp.",
        ),
    ],
    gives: Gives::Thing(Kind::Device),
    right: Right::Configure,
    target: Target::One(Kind::Server),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const SET: Action = Action {
    name: "device.set",
    sentence: "Changes how a device is called and reached. What is not named stays.",
    inputs: &[
        Input::optional("name", NAME, "What people call it."),
        Input::optional(
            "address",
            ADDRESS,
            "Its IPv4 address. The password has to be entered again with it.",
        ),
        Input::optional("port", PORT, "Its port. 0: the usual ones."),
        Input::optional(
            "login",
            LOGIN,
            "The user name at the device. Empty: no login and no password.",
        ),
        Input::optional("password", PASSWORD, "The password. Empty: none."),
        Input::optional(
            "path",
            PATH,
            "The path of the RTSP address, for the driver rtsp.",
        ),
        Input::optional("is_on", Type::YesNo, "Whether it is used."),
    ],
    gives: Gives::Thing(Kind::Device),
    right: Right::Configure,
    target: Target::Many(Kind::Device),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const REMOVE: Action = Action {
    name: "device.remove",
    sentence: "Removes a device with its cameras, which are then no longer recorded.",
    inputs: &[],
    gives: Gives::Nothing,
    right: Right::Configure,
    target: Target::Many(Kind::Device),
    effect: Effect::Loses,
    runs: Runs::AtOnce,
};

pub const TRUST: Action = Action {
    name: "device.trust",
    sentence: "Trusts a device anew: forgets the certificate and the way to sign in from the first \
               contact, and remembers those of the next one. For a device that is refused because \
               its certificate was renewed, it was replaced, or its encryption was turned off on \
               purpose.",
    inputs: &[],
    gives: Gives::Thing(Kind::Device),
    right: Right::Configure,
    target: Target::One(Kind::Device),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const RETRY: Action = Action {
    name: "device.retry",
    sentence: "Tries a device now, with the streams of its cameras, instead of waiting for the \
               next attempt. What works already is not disturbed.",
    inputs: &[],
    gives: Gives::Nothing,
    right: Right::Operate,
    target: Target::Many(Kind::Device),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

#[derive(Deserialize)]
struct Add {
    driver: String,
    address: String,
    port: Option<u16>,
    login: Option<String>,
    password: Option<Secret>,
    name: Option<String>,
    path: Option<String>,
}

#[derive(Deserialize)]
struct Set {
    name: Option<String>,
    address: Option<String>,
    port: Option<u16>,
    login: Option<String>,
    password: Option<Secret>,
    path: Option<String>,
    is_on: Option<bool>,
}

pub(crate) fn register(config: &Config, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
    catalogue.register(ADD, with(config, add))?;
    catalogue.register(SET, with(config, set))?;
    catalogue.register(REMOVE, with(config, remove))?;
    catalogue.register(TRUST, with(config, trust))?;
    catalogue.register(RETRY, with(config, retry))
}

async fn add(this: Config, order: Order<Add>) -> Result<Done, ApiError> {
    let server: ServerId = order.id()?;
    let given = &order.inputs;
    let world = this.world().await?;
    let is_accepted = world
        .server(server.as_str())
        .is_some_and(|one| one.state == RegistrationState::Accepted);
    if !is_accepted {
        return Err(ApiError::new(
            "device.server_not_accepted",
            "The device was not added, because this recording server does not belong to the \
             system yet: accept the server first.",
        ));
    }
    let db = this.db()?;
    let address = ipv4(&given.address)?;
    let id: DeviceId = db.new_id().await.map_err(|why| query_error(&why))?;
    let user = given.login.as_deref().unwrap_or_default();
    let password = password(&this, &id, given.password.as_ref(), Some(user))?;
    let name = given.name.clone().filter(|name| !name.is_empty());
    let name = name.unwrap_or_else(|| address.to_string());
    let mut device = Device {
        id,
        server,
        name: DisplayName::parse(&name).map_err(|e| e.api_error())?,
        driver: Word::parse(&given.driver).map_err(|e| e.api_error())?,
        settings: BTreeMap::new(),
        address,
        port: given.port.and_then(NonZeroU16::new),
        login: login(Some(user))?,
        is_on: true,
        seen: DeviceSeen::default(),
    };
    if given.path.is_some() || given.driver == RTSP {
        set_path(&mut device, given.path.as_deref().unwrap_or_default())?;
    }
    // The database refuses it too; a trial has to know before.
    let there = world.home(Kind::Server, device.server.as_str());
    let taken = there.is_some_and(|(_, part)| {
        let mut all = part.devices.values();
        all.any(|one| (one.address, one.port) == (device.address, device.port))
    });
    if taken {
        let taken = bh_db::DbError::Duplicate {
            rule: "bh_device_address_once".to_owned(),
        };
        return Err(query_error(&taken));
    }
    let after = shown(&device, &password);
    let done = Done::giving(&device)?.changed(Json::Null, after);
    if !order.trial {
        this.change(async move {
            let tree = DeviceTree {
                device,
                sensors: Vec::new(),
                streams: Vec::new(),
            };
            save(&db, &tree, &password).await
        })
        .await?;
    }
    Ok(done)
}

async fn set(this: Config, order: Order<Set>) -> Result<Done, ApiError> {
    let id: DeviceId = order.id()?;
    let inputs = Arc::clone(&order.inputs);
    let password = password(
        &this,
        &id,
        inputs.password.as_ref(),
        inputs.login.as_deref(),
    )?;
    let address = inputs.address.as_deref().map(ipv4).transpose()?;
    if let (Some(address), Password::Keep) = (address, &password) {
        // Whoever may change the address could otherwise have the password sent to themselves.
        let world = this.world().await?;
        let home = world.home(Kind::Device, id.as_str());
        let known = home.and_then(|(_, part)| part.devices.get(id.as_str()));
        let stored = this.db()?.device_password(&id).await;
        let has_password = stored.map_err(|why| query_error(&why))?.is_some();
        if has_password && known.is_none_or(|known| known.address != address) {
            return Err(ApiError::new(
                "device.password_needed",
                "The address was not changed, because the stored password is only for the old \
                 one: enter the password of the device together with the new address.",
            ));
        }
    }
    let is_other_password = !matches!(password, Password::Keep);
    let has_password = matches!(password, Password::Sealed(_));
    let edited = this.edit(id, order.trial, password, move |tree| {
        let device = &mut tree.device;
        if let Some(name) = &inputs.name {
            device.name = DisplayName::parse(name).map_err(|e| e.api_error())?;
        }
        device.address = address.unwrap_or(device.address);
        if let Some(port) = inputs.port {
            device.port = NonZeroU16::new(port);
        }
        if let Some(name) = &inputs.login {
            device.login = login(Some(name))?;
        }
        if has_password && device.login.is_none() {
            return Err(login_needed());
        }
        device.is_on = inputs.is_on.unwrap_or(device.is_on);
        if let Some(path) = &inputs.path {
            let before = device.settings.get(settings::PATH).cloned();
            set_path(device, path)?;
            if device.settings.get(settings::PATH) != before.as_ref() {
                // They are other streams now. The cameras stay, and with them the recordings.
                tree.streams.clear();
                for sensor in &mut tree.sensors {
                    sensor.uses = Default::default();
                }
            }
        }
        Ok(())
    });
    let (before, after) = edited.await?;
    let mut changed = json(&after.device);
    if is_other_password {
        changed["password"] = "***".into();
    }
    Ok(Done::giving(&after.device)?.changed(json(&before.device), changed))
}

async fn remove(this: Config, order: Order<bh_action::NoInputs>) -> Result<Done, ApiError> {
    let id: DeviceId = order.id()?;
    let db = this.db()?;
    let tree = db.device(&id).await.map_err(|why| query_error(&why))?;
    let tree = tree.ok_or_else(|| not_found(&id))?;
    if !order.trial {
        this.change(async move {
            let removed = db.remove_device(&id).await;
            let was_there = removed.map_err(|why| query_error(&why))?;
            was_there.then_some(()).ok_or_else(|| not_found(&id))
        })
        .await?;
    }
    Ok(Done::nothing().changed(json(&tree.device), Json::Null))
}

async fn trust(this: Config, order: Order<bh_action::NoInputs>) -> Result<Done, ApiError> {
    let id: DeviceId = order.id()?;
    let (db, trial) = (this.db()?, order.trial);
    let work = async move {
        let tree = db.device(&id).await.map_err(|why| query_error(&why))?;
        let before = tree.ok_or_else(|| not_found(&id))?.device;
        let mut after = before.clone();
        after.seen.certificate = None;
        after.seen.way = None;
        if !trial {
            // It raises the revision, so the recording server connects again at once.
            let saved = db.save_seen(&id, &after.seen, &[]).await;
            saved.map_err(|why| query_error(&why))?;
        }
        Ok((before, after))
    };
    let (before, after) = this.change(work).await?;
    Ok(Done::giving(&after)?.changed(json(&before), json(&after)))
}

async fn retry(this: Config, order: Order<bh_action::NoInputs>) -> Result<Done, ApiError> {
    let edited = this.edit(order.id()?, order.trial, Password::Keep, |tree| {
        settings::raise_retry(&mut tree.device);
        Ok(())
    });
    let (before, after) = edited.await?;
    let shown = |tree: &DeviceTree| serde_json::json!({ "retry": settings::retry(&tree.device) });
    Ok(Done::nothing().changed(shown(&before), shown(&after)))
}

/// The device, and whether a password was stored with it, but never which.
fn shown(device: &Device, password: &Password) -> Json {
    let mut shown = json(device);
    if matches!(password, Password::Sealed(_)) {
        shown["password"] = "***".into();
    }
    shown
}

fn password(
    config: &Config,
    id: &DeviceId,
    given: Option<&Secret>,
    login: Option<&str>,
) -> Result<Password, ApiError> {
    match given.map(Secret::reveal) {
        Some("") => Ok(Password::Clear),
        Some(_) if login == Some("") => Err(login_needed()),
        Some(password) => Ok(Password::Sealed(config.seal(id, password)?)),
        None if login == Some("") => Ok(Password::Clear),
        None => Ok(Password::Keep),
    }
}

fn login_needed() -> ApiError {
    ApiError::new(
        "device.login_needed",
        "Nothing was stored, because a password was entered without a user name: enter both, or \
         neither.",
    )
}

fn login(given: Option<&str>) -> Result<Option<LoginName>, ApiError> {
    let given = given.filter(|name| !name.is_empty());
    given
        .map(LoginName::parse)
        .transpose()
        .map_err(|e| e.api_error())
}

fn ipv4(text: &str) -> Result<Ipv4Addr, ApiError> {
    text.trim().parse().map_err(|_| {
        let sentence = format!(
            "{text:?} is not an IPv4 address: enter four numbers from 0 to 255 with dots between \
             them, such as 192.0.2.20."
        );
        ApiError::new("device.address_invalid", sentence).with("given", text)
    })
}

fn set_path(device: &mut Device, path: &str) -> Result<(), ApiError> {
    if device.driver.as_str() != RTSP {
        return Err(ApiError::new(
            "device.path_not_used",
            "Nothing was stored, because only a device with the driver rtsp has a path: leave \
             the path out, or choose that driver.",
        ));
    }
    if path.trim().is_empty() {
        return Err(ApiError::new(
            "device.path_needed",
            "Nothing was stored, because the driver rtsp needs the path of the video: enter what \
             stands behind the address in the manual of the camera, such as /live.",
        ));
    }
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    // It becomes the key of the stream.
    DriverKey::parse(&path).map_err(|e| e.api_error())?;
    device
        .settings
        .insert(settings::PATH.to_owned(), Value::Text(path));
    Ok(())
}
