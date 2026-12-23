//! The device service: the clock, the other services, and what the device is.

use bh_media::UtcMicros;

use crate::address::{self, Door, Place};
use crate::read::{Node, Read, attribute, child, child_text, children, truth, value};
use crate::soap::{DEVICE, EVENTS, MEDIA1, MEDIA2, Question, Service, TT};
use crate::time::from_parts;
use crate::write::element;

const PTZ: &str = "http://www.onvif.org/ver20/ptz/wsdl";
const IMAGING: &str = "http://www.onvif.org/ver20/imaging/wsdl";
/// Of the profiles and of the rest in the scopes.
const MAX_SCOPES: usize = 32;
const MAX_SCOPE: usize = 256;

/// Every device has its first service here.
pub const DEVICE_PATH: &str = "/onvif/device_service";

/// What the device says it is. `None` where it says nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Information {
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    pub hardware: Option<String>,
}

/// What a device tells anybody who searches for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scopes {
    pub name: Option<String>,
    pub hardware: Option<String>,
    /// The ONVIF profiles it claims, such as `T` or `Streaming`.
    pub profiles: Vec<String>,
    /// The rest as text, such as `location/city/Example`.
    pub others: Vec<String>,
}

/// Where the services we use are, as the device names them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Services {
    pub device: Option<String>,
    pub media1: Option<String>,
    pub media2: Option<String>,
    pub events: Option<String>,
    /// Namespace and address of the rest.
    pub others: Vec<(String, String)>,
    /// How many event receivers the device takes.
    pub max_pull_points: Option<u32>,
}

/// The same at the host and the port we know.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub media1: Option<Place>,
    pub media2: Option<Place>,
    pub events: Option<Place>,
    pub others: Vec<(String, Place)>,
    pub max_pull_points: Option<u32>,
    /// The port the device names for itself.
    pub own_port: Option<u16>,
}

impl Services {
    pub fn places(&self, door: &Door) -> Places {
        let device = self.device.as_deref();
        let own_port = device.and_then(|address| address::own_port(address, door));
        let place = |named: &Option<String>| address::place(named.as_deref()?, door, own_port);
        Places {
            media1: place(&self.media1),
            media2: place(&self.media2),
            events: place(&self.events),
            others: self
                .others
                .iter()
                .filter_map(|(name, address)| {
                    Some((name.clone(), address::place(address, door, own_port)?))
                })
                .collect(),
            max_pull_points: self.max_pull_points,
            own_port,
        }
    }
}

fn ask(name: &'static str, inside: String) -> Question {
    Question::new(Service::Device, name, inside)
}

/// Anybody may ask it, without a login.
pub fn clock() -> Question {
    ask("GetSystemDateAndTime", String::new())
}

/// `None` when the device does not say its time in UTC.
pub fn read_clock(answer: Node<'_, '_>) -> Read<Option<UtcMicros>> {
    let clock = child(answer, DEVICE, "SystemDateAndTime").ok_or("it holds no time")?;
    let Some(utc) = child(clock, TT, "UTCDateTime") else {
        return Ok(None);
    };
    let numbers = |part: &str, names: [&str; 3]| -> Option<[i64; 3]> {
        let part = child(utc, TT, part)?;
        let [one, two, three] = names.map(|name| value::<i64>(part, name));
        Some([one?, two?, three?])
    };
    Ok(numbers("Date", ["Year", "Month", "Day"])
        .zip(numbers("Time", ["Hour", "Minute", "Second"]))
        .and_then(|(date, time)| from_parts(date, time)))
}

pub fn information() -> Question {
    ask("GetDeviceInformation", String::new())
}

pub fn read_information(answer: Node<'_, '_>) -> Read<Information> {
    let said = |name| child_text(answer, DEVICE, name);
    Ok(Information {
        manufacturer: said("Manufacturer"),
        model: said("Model"),
        firmware: said("FirmwareVersion"),
        serial: said("SerialNumber"),
        hardware: said("HardwareId"),
    })
}

pub fn services() -> Question {
    ask("GetServices", element("q:IncludeCapability", true))
}

pub fn read_services(answer: Node<'_, '_>) -> Read<Services> {
    let mut services = Services::default();
    for service in children(answer, DEVICE, "Service") {
        let address = child_text(service, DEVICE, "XAddr");
        let namespace = child_text(service, DEVICE, "Namespace").unwrap_or_default();
        match namespace.as_str() {
            DEVICE => services.device = address,
            MEDIA1 => services.media1 = address,
            MEDIA2 => services.media2 = address,
            EVENTS => {
                services.events = address;
                services.max_pull_points = child(service, DEVICE, "Capabilities")
                    .and_then(|inside| child(inside, EVENTS, "Capabilities"))
                    .and_then(|own| attribute(own, "MaxPullPoints"));
            }
            other => services
                .others
                .extend(address.map(|address| (other.to_owned(), address))),
        }
    }
    if services.media1.is_none() && services.media2.is_none() && services.events.is_none() {
        return Err("it lists no service we use".to_owned());
    }
    Ok(services)
}

/// For devices that do not know `GetServices`. Media2 is never in the answer.
pub fn capabilities() -> Question {
    ask("GetCapabilities", element("q:Category", "All"))
}

pub fn read_capabilities(answer: Node<'_, '_>) -> Read<Services> {
    let all = child(answer, DEVICE, "Capabilities").ok_or("it holds no capabilities")?;
    let address = |name| child_text(child(all, TT, name)?, TT, "XAddr");
    Ok(Services {
        device: address("Device"),
        media1: address("Media"),
        media2: None,
        events: address("Events"),
        others: [("PTZ", PTZ), ("Imaging", IMAGING)]
            .into_iter()
            .filter_map(|(part, name)| Some((name.to_owned(), address(part)?)))
            .collect(),
        max_pull_points: None,
    })
}

pub fn service_capabilities() -> Question {
    ask("GetServiceCapabilities", String::new())
}

/// Whether the device takes the ONVIF token.
pub fn read_takes_token(answer: Node<'_, '_>) -> Read<bool> {
    Ok(child(answer, DEVICE, "Capabilities")
        .and_then(|all| child(all, DEVICE, "Security"))
        .and_then(|security| security.attribute("UsernameToken"))
        .and_then(truth)
        .unwrap_or(false))
}

pub fn scopes() -> Question {
    ask("GetScopes", String::new())
}

pub fn read_scopes(answer: Node<'_, '_>) -> Read<Scopes> {
    let mut scopes = Scopes::default();
    children(answer, DEVICE, "Scopes")
        .filter_map(|scope| child_text(scope, TT, "ScopeItem"))
        .for_each(|item| scopes.add(&item));
    Ok(scopes)
}

impl Scopes {
    /// From a list with spaces in between, as the answer to a search holds it.
    pub fn from_list(text: &str) -> Self {
        let mut scopes = Self::default();
        text.split_whitespace().for_each(|item| scopes.add(item));
        scopes
    }

    fn add(&mut self, item: &str) {
        let path = item.strip_prefix("onvif://www.onvif.org/");
        let (kind, named) = path
            .and_then(|path| path.split_once('/'))
            .unwrap_or_default();
        let (list, text) = match kind.to_ascii_lowercase().as_str() {
            "name" => return self.name = plain(named),
            "hardware" => return self.hardware = plain(named),
            "profile" => (&mut self.profiles, plain(named)),
            _ => (&mut self.others, plain(path.unwrap_or(item))),
        };
        if list.len() < MAX_SCOPES {
            list.extend(text);
        }
    }
}

/// One line for a person, cut. `None` when nothing is left.
fn plain(text: &str) -> Option<String> {
    let mut line = String::new();
    for c in decoded(text).chars().filter(|c| !c.is_control()) {
        if line.len() + c.len_utf8() > MAX_SCOPE {
            break;
        }
        line.push(c);
    }
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// `%20` and the like. What is no such code stays as it is.
fn decoded(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, behind)) = rest.split_first() {
        let code = (*first == b'%')
            .then(|| behind.split_at_checked(2))
            .flatten()
            .and_then(|(code, after)| {
                let code = std::str::from_utf8(code).ok()?;
                Some((u8::from_str_radix(code, 16).ok()?, after))
            });
        let (byte, after) = code.unwrap_or((*first, behind));
        bytes.push(byte);
        rest = after;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_are_decoded() {
        assert_eq!(decoded("Front%20door%zz%"), "Front door%zz%");
        assert_eq!(decoded("%C3%A4"), "\u{e4}");
    }
}
