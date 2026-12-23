//! What a driver says about itself, and how it searches.

use std::net::Ipv4Addr;

use super::describe::Function;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// The text id the model names the driver by, such as `onvif`. It never changes.
    pub id: &'static str,
    pub name: &'static str,
    /// Empty when the driver is for devices of any maker.
    pub makers: &'static [&'static str],
    pub can: &'static [Function],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Search {
    /// The network in which the server has this address. With `0.0.0.0` the system chooses one
    /// of its networks; the others are not searched.
    Network { own: Ipv4Addr },
    /// Every address from the first to the last, both included.
    Range { first: Ipv4Addr, last: Ipv4Addr },
}

/// A device that answered. The texts are its own and nothing proves them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Where it answered from: what a person adds it by.
    pub address: String,
    /// `None`: the usual ones, which the driver tries in its order.
    pub port: Option<u16>,
    /// The addresses it names for its service, over HTTP and HTTPS. To show, not to follow.
    pub services: Vec<String>,
    pub name: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub mac: Option<String>,
    /// What else it says about itself, such as `location/city/Example`.
    pub about: Vec<String>,
    pub how: HowFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HowFound {
    WsDiscovery,
    Mdns,
    Range,
}
