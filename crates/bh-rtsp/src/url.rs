//! Addresses of streams, `rtsp://host:port/path`, without a login in them.

use std::fmt;

const SCHEME: &str = "rtsp://";
/// Only in what a camera gives. How a stream is encrypted is a setting, so nobody types it.
const SECURE_SCHEME: &str = "rtsps://";
const USUAL_PORT: u16 = 554;
const MAX_BYTES: usize = 2048;

/// Where a stream is. The part behind `?` may hold a secret, so `{:?}` leaves it out.
#[derive(Clone, PartialEq, Eq)]
pub struct RtspUrl {
    host: String,
    port: u16,
    path: String,
}

/// Why a text is not an address. It does not repeat the text, which may hold a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlError {
    Scheme,
    Login,
    Host,
    Port,
    Path,
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Scheme => "The address of a stream begins with rtsp://.",
            Self::Login => "User and password do not belong into the address. Enter them apart.",
            Self::Host => "The address needs a host name or an IPv4 address.",
            Self::Port => "The port is a number from 1 to 65535.",
            Self::Path => "The path is too long, or has a space or a letter outside of ASCII.",
        })
    }
}

impl std::error::Error for UrlError {}

impl RtspUrl {
    pub fn parse(text: &str) -> Result<Self, UrlError> {
        let rest = without(SCHEME, text.trim()).ok_or(UrlError::Scheme)?;
        let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        if authority.contains('@') {
            return Err(UrlError::Login);
        }
        let (host, port) = match authority.split_once(':') {
            None => (authority, USUAL_PORT),
            Some((host, port)) => (host, port.parse().map_err(|_| UrlError::Port)?),
        };
        Self::new(host, port, path)
    }

    /// `path` with everything behind it; a missing `/` in front is added.
    pub fn new(host: &str, port: u16, path: &str) -> Result<Self, UrlError> {
        let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        if host.is_empty() || host.len() > 253 || !host.chars().all(known) {
            return Err(UrlError::Host);
        }
        if port == 0 {
            return Err(UrlError::Port);
        }
        let slash = if path.is_empty() || path.starts_with('/') {
            ""
        } else {
            "/"
        };
        let path = format!("{slash}{path}");
        if !path.is_empty() && !can_be_sent(&path) {
            return Err(UrlError::Path);
        }
        Ok(Self {
            host: host.to_owned(),
            port,
            path,
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// With everything behind it, as it stands in a request over HTTP.
    pub(crate) fn whole_path(&self) -> &str {
        if self.path.is_empty() {
            "/"
        } else {
            &self.path
        }
    }

    /// Without what stands behind `?`.
    pub fn path(&self) -> &str {
        self.path.split('?').next().unwrap_or_default()
    }
}

/// As it is sent.
impl fmt::Display for RtspUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{SCHEME}{}", self.host)?;
        if self.port != USUAL_PORT {
            write!(f, ":{}", self.port)?;
        }
        f.write_str(&self.path)
    }
}

impl fmt::Debug for RtspUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{SCHEME}{}:{}{}", self.host, self.port, self.path())
    }
}

fn without<'a>(scheme: &str, text: &'a str) -> Option<&'a str> {
    let (given, rest) = text.split_at_checked(scheme.len())?;
    given.eq_ignore_ascii_case(scheme).then_some(rest)
}

fn split_scheme(text: &str) -> Option<(&'static str, &str)> {
    let mut known = [SCHEME, SECURE_SCHEME].into_iter();
    known.find_map(|scheme| Some((scheme, without(scheme, text)?)))
}

/// Nothing that would end the line of a request.
fn can_be_sent(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_BYTES && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// A whole address a camera gave, for use in our requests; a login in it is left out. It is
/// never connected to: every request goes over the connection that is open.
pub(crate) fn given(text: &str) -> Option<String> {
    let (scheme, rest) = split_scheme(text.trim())?;
    let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let host = authority.rsplit('@').next().unwrap_or_default();
    let url = format!("{scheme}{host}{path}");
    (!host.is_empty() && can_be_sent(&url)).then_some(url)
}

/// The address a `control` line in a description means. A relative one is put behind the base,
/// also behind a query, as cameras expect it, and not by the rules for web addresses.
pub(crate) fn resolve(base: &str, control: Option<&str>) -> Option<String> {
    let control = control.map_or("", str::trim);
    if control.is_empty() || control == "*" {
        return Some(base.to_owned());
    }
    if split_scheme(control).is_some() {
        return given(control);
    }
    let url = format!(
        "{}/{}",
        base.trim_end_matches('/'),
        control.trim_start_matches('/')
    );
    can_be_sent(&url).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_and_written() {
        for (text, written) in [
            ("rtsp://192.0.2.20", "rtsp://192.0.2.20"),
            (" RTSP://192.0.2.20:554/a ", "rtsp://192.0.2.20/a"),
            (
                "rtsp://cam.example:8554/a?b=1/2",
                "rtsp://cam.example:8554/a?b=1/2",
            ),
            ("rtsp://cam.example?b=1", "rtsp://cam.example/?b=1"),
        ] {
            assert_eq!(RtspUrl::parse(text).unwrap().to_string(), written);
        }
        let url = RtspUrl::new("192.0.2.20", 554, "live?pwd=hunter2").unwrap();
        assert_eq!(url.path(), "/live");
        assert!(!format!("{url:?}").contains("hunter2"));
    }

    #[test]
    fn what_is_no_address_is_refused() {
        for (text, error) in [
            ("", UrlError::Scheme),
            ("http://192.0.2.20/", UrlError::Scheme),
            ("rtsps://192.0.2.20/", UrlError::Scheme),
            ("rtsp:/\u{e4}\u{e4}", UrlError::Scheme),
            ("rtsp://", UrlError::Host),
            ("rtsp://[2001:db8::1]/", UrlError::Port),
            ("rtsp://a b/", UrlError::Host),
            ("rtsp://vms:hunter2@192.0.2.20/", UrlError::Login),
            ("rtsp://192.0.2.20:0/", UrlError::Port),
            ("rtsp://192.0.2.20:99999/", UrlError::Port),
            ("rtsp://192.0.2.20/a b", UrlError::Path),
            ("rtsp://192.0.2.20/a\r\nX: y", UrlError::Path),
        ] {
            assert_eq!(RtspUrl::parse(text), Err(error), "{text}");
        }
    }

    #[test]
    fn control_addresses() {
        let base = "rtsp://192.0.2.20/a/";
        for (control, url) in [
            (None, Some("rtsp://192.0.2.20/a/")),
            (Some("*"), Some("rtsp://192.0.2.20/a/")),
            (Some("trackID=1"), Some("rtsp://192.0.2.20/a/trackID=1")),
            (Some("/trackID=1"), Some("rtsp://192.0.2.20/a/trackID=1")),
            (
                Some("rtsp://u:p@192.0.2.20/b?c"),
                Some("rtsp://192.0.2.20/b?c"),
            ),
            (Some("RTSPS://192.0.2.20/b"), Some("rtsps://192.0.2.20/b")),
            (Some("a b"), None),
            (Some("rtsp://"), None),
        ] {
            assert_eq!(resolve(base, control).as_deref(), url, "{control:?}");
        }
        assert_eq!(
            resolve("rtsp://192.0.2.20/a?b=1", Some("t=0")).unwrap(),
            "rtsp://192.0.2.20/a?b=1/t=0"
        );
    }
}
