//! For tests only: a small configuration. The tests of this crate and of the recording server use
//! it; no program does.

// The exception for tests in clippy.toml does not reach a module that is always built.
#![allow(clippy::unwrap_used)]

use bh_model::change::{ConfigChange, Put, Revision};
use bh_model::id::DeviceId;
use bh_model::text::Secret;
use serde_json::json;

use crate::{DevicePassword, Handed};

pub const SERVER: &str = "00000000-0000-4000-8000-000000000001";
pub const STORAGE: &str = "00000000-0000-4000-8000-000000000002";
pub const DEVICE: &str = "00000000-0000-4000-8000-000000000003";
pub const SENSOR: &str = "00000000-0000-4000-8000-000000000004";
pub const LARGE: &str = "00000000-0000-4000-8000-000000000005";
pub const SMALL: &str = "00000000-0000-4000-8000-000000000006";
const RULE: &str = "00000000-0000-4000-8000-000000000007";
pub const PASSWORD: &str = "only for the tests";

/// A camera with a large and a small stream, a storage and the rule that comes with the system.
pub fn puts() -> Vec<Put> {
    puts_at("recordings")
}

pub fn puts_at(path: &str) -> Vec<Put> {
    let stream = |id: &str, key: &str, width: u32, height: u32| {
        json!({"kind": "stream", "value": {
            "id": id, "sensor": SENSOR, "key": key, "name": key, "profile": "camera",
            "wish": {}, "always_runs": false,
            "offer": {"codec": "h264", "size": {"width": width, "height": height}},
        }})
    };
    let all = json!([
        {"kind": "storage", "value": {
            "id": STORAGE, "server": SERVER, "name": "Recordings", "path": path,
            "keep": {"days": 30, "limit_gb": null}, "reserve_gb": 1, "is_default": true,
        }},
        {"kind": "device", "value": {
            "id": DEVICE, "server": SERVER, "name": "Gate", "driver": "rtsp",
            "address": "192.0.2.20", "port": null, "login": "viewer", "is_on": true,
        }},
        {"kind": "sensor", "value": {
            "id": SENSOR, "device": DEVICE, "number": 1, "key": "cam", "name": "Gate",
            "is_on": true, "storage": null,
        }},
        stream(LARGE, "large", 1920, 1080),
        stream(SMALL, "small", 640, 360),
    ]);
    let mut all: Vec<Put> = serde_json::from_value(all).unwrap();
    let rule = bh_model::rule::Rule::shipped(bh_model::id::RuleId::parse(RULE).unwrap());
    all.push(Put::Rule(rule));
    all
}

pub fn handed(revision: u64, full: bool, put: Vec<Put>) -> Handed {
    let is_device = |put: &Put| matches!(put, Put::Device(one) if one.id.as_str() == DEVICE);
    let password = DevicePassword {
        device: DeviceId::parse(DEVICE).unwrap(),
        password: Secret::new(PASSWORD.to_owned()),
    };
    let passwords = put.iter().any(is_device).then_some(password);
    Handed {
        change: ConfigChange {
            revision: Revision(revision),
            full,
            put,
            gone: Vec::new(),
        },
        passwords: passwords.into_iter().collect(),
    }
}
