//! Addresses a device names. Port and path are taken from them; the host is always the one a
//! person typed, so no device can send our login to another machine.

use bh_model::fingerprint::Fingerprint;

pub const HTTPS_PORT: u16 = 443;
pub const HTTP_PORT: u16 = 80;
const MAX_BYTES: usize = 4096;

/// Where a service of the device is asked, at the host we know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub port: u16,
    /// With the query, never empty.
    pub path: String,
}

/// How the camera is reached, found at the first contact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    pub port: u16,
    pub lock: Lock,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lock {
    /// HTTPS, with the certificate every connection has to show.
    Encrypted(Fingerprint),
    /// HTTP, and why.
    Open(String),
}

impl Door {
    pub fn certificate(&self) -> Option<&Fingerprint> {
        match &self.lock {
            Lock::Encrypted(certificate) => Some(certificate),
            Lock::Open(_) => None,
        }
    }

    /// What the addresses of this way begin with, and their usual port.
    fn scheme(&self) -> (&'static str, u16) {
        match self.lock {
            Lock::Encrypted(_) => ("https", HTTPS_PORT),
            Lock::Open(_) => ("http", HTTP_PORT),
        }
    }
}

struct Url<'a> {
    scheme: String,
    port: Option<u16>,
    /// From the first slash on, with the query.
    path: &'a str,
}

fn read(text: &str) -> Option<Url<'_>> {
    let text = text.trim();
    // What does not belong into an address could end a line of a request.
    if text.len() > MAX_BYTES || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    let (scheme, rest) = text.split_once("://")?;
    let rest = rest.split_once('#').map_or(rest, |(rest, _)| rest);
    let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    // The colons inside an IPv6 address stand before its bracket.
    let behind = host.rsplit_once(']').map_or(host, |(_, behind)| behind);
    let port = match behind.rsplit_once(':') {
        None | Some((_, "")) => None,
        Some((_, port)) => Some(port.parse().ok()?),
    };
    Some(Url {
        scheme: scheme.to_ascii_lowercase(),
        port,
        path,
    })
}

fn full_path(path: &str) -> String {
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("{slash}{path}")
}

/// The port in an address of the way we came by, as the device sees itself.
pub fn own_port(address: &str, door: &Door) -> Option<u16> {
    let url = read(address)?;
    let (scheme, usual) = door.scheme();
    (url.scheme == scheme).then_some(url.port.unwrap_or(usual))
}

/// `door` is what answered us, `own` the port the device names for itself: where they differ,
/// something in between translates, and `door` is right. An address of the other scheme keeps
/// only its path: many cameras name `http` whichever way they are asked, and following it would
/// leave the encryption.
pub fn place(address: &str, door: &Door, own: Option<u16>) -> Option<Place> {
    let url = read(address)?;
    let (scheme, usual) = door.scheme();
    let port = match url.scheme.as_str() {
        named if named == scheme => Some(url.port.unwrap_or(usual))
            .filter(|port| Some(*port) != own)
            .unwrap_or(door.port),
        "http" | "https" => door.port,
        _ => return None,
    };
    Some(Place {
        port,
        path: full_path(url.path),
    })
}

/// The address of a stream with the host we know and without a login.
pub fn stream(address: &str, host: &str) -> Option<String> {
    let url = read(address)?;
    if !matches!(url.scheme.as_str(), "rtsp" | "rtsps") {
        return None;
    }
    let port = url.port.map(|port| format!(":{port}")).unwrap_or_default();
    Some(format!(
        "{}://{}{port}{}",
        url.scheme,
        bracketed(host),
        full_path(url.path)
    ))
}

/// The address of a stream inside HTTP or HTTPS, as one for the RTSP in the tunnel. Devices name
/// `http`, `https` or `rtsp`; a port of the first two is that of the tunnel and is left out.
pub fn tunnelled(address: &str, host: &str) -> Option<String> {
    let url = read(address)?;
    if !matches!(url.scheme.as_str(), "http" | "https") {
        return stream(address, host);
    }
    Some(format!("rtsp://{}{}", bracketed(host), full_path(url.path)))
}

/// Whether it is a whole address of HTTP or HTTPS, without a login in it.
pub fn is_web(address: &str) -> bool {
    let Some(url) = read(address) else {
        return false;
    };
    let host = address
        .split_once("://")
        .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
        .unwrap_or_default();
    matches!(url.scheme.as_str(), "http" | "https") && !host.is_empty() && !host.contains('@')
}

/// An IPv6 address stands in brackets where a port may follow.
pub fn bracketed(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(port: u16) -> Door {
        let lock = Lock::Open("the test says so".to_owned());
        Door { port, lock }
    }

    fn found(address: &str, typed: u16, own: Option<u16>) -> Option<(u16, String)> {
        place(address, &open(typed), own).map(|place| (place.port, place.path))
    }

    #[test]
    fn an_address_never_leaves_the_encryption() {
        let door = Door {
            port: 8443,
            lock: Lock::Encrypted(Fingerprint::parse(&"ab".repeat(32)).unwrap()),
        };
        let own = own_port("https://192.0.2.1/onvif/device_service", &door);
        assert_eq!(own, Some(443));
        assert_eq!(own_port("http://192.0.2.1/x", &door), None);
        for (address, port) in [
            ("http://192.0.2.1:81/e", 8443),
            ("https://192.0.2.1/e", 8443),
            ("https://198.51.100.9:444/e", 444),
        ] {
            assert_eq!(place(address, &door, own).unwrap().port, port, "{address}");
        }
    }

    #[test]
    fn only_port_and_path_are_taken() {
        for (address, port, path) in [
            ("http://198.51.100.9/onvif/Media", 80, "/onvif/Media"),
            ("http://u:p@vms.example:81/a?b=1#c", 81, "/a?b=1"),
            (" HTTP://[2001:db8::1]:82?x ", 82, "/?x"),
            ("http://[2001:db8::1]", 80, "/"),
            ("https://192.0.2.1:8443/s", 8080, "/s"),
        ] {
            assert_eq!(found(address, 8080, None), Some((port, path.to_owned())));
        }
    }

    #[test]
    fn a_translated_port_is_kept() {
        let own = own_port("http://192.0.2.1/onvif/device_service", &open(8080));
        assert_eq!(own, Some(80));
        assert_eq!(found("http://192.0.2.1/e", 8080, own).unwrap().0, 8080);
        assert_eq!(found("http://192.0.2.1:81/e", 8080, own).unwrap().0, 81);
    }

    #[test]
    fn what_is_no_address_is_refused() {
        for address in [
            "",
            "/onvif",
            "ftp://192.0.2.1/",
            "http://192.0.2.1:99999/",
            "http://192.0.2.1/a b",
            "http://192.0.2.1/a\r\nX: y",
            "http://192.0.2.1/\u{e4}",
        ] {
            assert_eq!(found(address, 80, None), None, "{address}");
        }
        assert_eq!(
            found(&format!("http://a/{}", "x".repeat(5000)), 80, None),
            None
        );
    }

    #[test]
    fn a_stream_loses_host_and_login() {
        let ours = |address| stream(address, "192.0.2.20");
        assert_eq!(
            ours("rtsp://root:pass@198.51.100.9:8554/a?p=1&q=2").as_deref(),
            Some("rtsp://192.0.2.20:8554/a?p=1&q=2")
        );
        assert_eq!(ours("rtsp://x/a").as_deref(), Some("rtsp://192.0.2.20/a"));
        assert_eq!(ours("http://x/a"), None);
        for address in ["https://u:p@198.51.100.9:8443/a?b", "RTSP://x/a?b"] {
            let inside = tunnelled(address, "192.0.2.20");
            assert_eq!(inside.as_deref(), Some("rtsp://192.0.2.20/a?b"));
        }
        assert_eq!(tunnelled("ftp://x/a", "192.0.2.20"), None);
        assert_eq!(
            stream("rtsp://x/a", "2001:db8::1").as_deref(),
            Some("rtsp://[2001:db8::1]/a")
        );
    }
}
