//! What the parts of a camera are called. A stream has the token of its profile as key. The other
//! parts have a word before their token, because a camera may call a sensor, an input and a
//! profile all `0`.

use bh_driver::Part;

pub(crate) const SENSOR: &str = "sensor:";
pub(crate) const MICROPHONE: &str = "microphone:";
pub(crate) const SPEAKER: &str = "speaker:";
pub(crate) const INPUT: &str = "input:";
pub(crate) const OUTPUT: &str = "output:";
/// With the token of the sensor: each has one, whichever profile carries it.
pub(crate) const METADATA: &str = "metadata:";
/// The part of an event that names none we know.
pub(crate) const DEVICE: &str = "device";
/// The model keeps no longer keys.
const MAX_KEY: usize = 256;

pub(crate) fn key(kind: &str, token: &str) -> String {
    format!("{kind}{token}")
}

/// Whether the model can keep it. A camera that names a part otherwise does without it.
pub(crate) fn is_usable(key: &str) -> bool {
    !key.trim().is_empty() && key.chars().count() <= MAX_KEY && !key.chars().any(char::is_control)
}

/// Without a name the token stands for it.
pub(crate) fn part(kind: &str, token: &str, name: Option<&str>) -> Option<Part> {
    let key = key(kind, token);
    let name = name.map(str::trim).filter(|name| !name.is_empty());
    (!token.is_empty() && is_usable(&key)).then(|| Part {
        key,
        name: name.unwrap_or(token).to_owned(),
        ..Part::default()
    })
}
