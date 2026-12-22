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
    /// The network in which the server has this address.
    Network { own: Ipv4Addr },
    /// Every address from the first to the last, both included.
    Range { first: Ipv4Addr, last: Ipv4Addr },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub address: String,
    /// `None`: the usual ones, which the driver tries in its order.
    pub port: Option<u16>,
    pub name: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub mac: Option<String>,
    pub how: HowFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HowFound {
    WsDiscovery,
    Mdns,
    Range,
}
