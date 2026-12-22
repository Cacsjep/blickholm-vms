//! Addresses a device names. Port and path are taken from them; the host is always the one a
//! person typed, so no device can send our login to another machine.

const MAX_BYTES: usize = 4096;

/// Where a service of the device is asked, at the host we know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub port: u16,
    /// With the query, never empty.
    pub path: String,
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

/// The port of an `http` address, as the device sees itself.
pub(crate) fn http_port(address: &str) -> Option<u16> {
    let url = read(address)?;
    (url.scheme == "http").then_some(url.port.unwrap_or(80))
}

/// `typed` is the port that answered us, `own` the one the device names for itself: where they
/// differ, something in between translates, and `typed` is right. An `https` address of a device
/// that is asked over HTTP keeps only its path.
pub(crate) fn place(address: &str, typed: u16, own: Option<u16>) -> Option<Place> {
    let url = read(address)?;
    let port = match url.scheme.as_str() {
        "http" => Some(url.port.unwrap_or(80))
            .filter(|port| Some(*port) != own)
            .unwrap_or(typed),
        "https" => typed,
        _ => return None,
    };
    Some(Place {
        port,
        path: full_path(url.path),
    })
}

/// The address of a stream with the host we know and without a login.
pub(crate) fn stream(address: &str, host: &str) -> Option<String> {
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

/// An IPv6 address stands in brackets where a port may follow.
pub(crate) fn bracketed(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(address: &str, typed: u16, own: Option<u16>) -> Option<(u16, String)> {
        place(address, typed, own).map(|place| (place.port, place.path))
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
        let own = http_port("http://192.0.2.1/onvif/device_service");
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
        assert!(place(&format!("http://a/{}", "x".repeat(5000)), 80, None).is_none());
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
        assert_eq!(
            stream("rtsp://x/a", "2001:db8::1").as_deref(),
            Some("rtsp://[2001:db8::1]/a")
        );
    }
}
