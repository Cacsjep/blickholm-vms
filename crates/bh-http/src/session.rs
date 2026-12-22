//! What a request says about a signed-in user of the page: its cookies and where it was sent
//! from. Who the user is, the service's authenticator says (`Router::authenticator`).

use bh_model::user::User;
use hyper::HeaderMap;
use hyper::header::{COOKIE, HOST, ORIGIN};

use crate::access::Access;
use crate::request::Method;
use crate::response::Response;

/// The cookie that holds the token of a session.
pub const SESSION_COOKIE: &str = "bh_session";

/// The first cookie of this name.
pub(crate) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(known, _)| *known == name)
        .map(|(_, value)| value)
}

/// Refuses a change that a page of another server asks for in a browser. For requests over HTTPS;
/// the local channel has no pages.
pub(crate) fn check_origin(method: Method, headers: &HeaderMap) -> Result<(), Response> {
    if method == Method::Get {
        return Ok(());
    }
    check_page(headers)
}

/// Refuses what a page of another server asks for in a browser, whatever it is. A program that is
/// not a browser sends no `Origin`.
pub(crate) fn check_page(headers: &HeaderMap) -> Result<(), Response> {
    let Some(origin) = headers.get(ORIGIN) else {
        return Ok(());
    };
    let host = headers.get(HOST).map_or(&b""[..], |host| host.as_bytes());
    let own = origin
        .as_bytes()
        .strip_prefix(b"https://")
        .is_some_and(|origin| !host.is_empty() && origin.eq_ignore_ascii_case(host));
    if own {
        return Ok(());
    }
    let shown = |bytes: &[u8]| -> String {
        String::from_utf8_lossy(bytes)
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect()
    };
    let (origin, host) = (shown(origin.as_bytes()), shown(host));
    let sentence = format!(
        "This was asked for by a page of {origin}, and only a page of https://{host} may \
         ask for it: open the page of this server itself and try again."
    );
    Err(Response::error(403, "http.other_origin", sentence)
        .with_value("origin", origin)
        .with_value("host", host))
}

pub(crate) fn check_user(access: Access, user: Option<&User>) -> Result<(), Response> {
    if access == Access::User && user.is_none() {
        return Err(Response::error(
            401,
            "session.none",
            "Nobody is signed in, or the session has ended: sign in first.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, value.parse().unwrap());
        }
        headers
    }

    #[test]
    fn a_cookie_is_found_among_others() {
        let sent = headers(&[
            ("cookie", "a=1; bh_session=t=k ;b"),
            ("cookie", "bh_session=second; c=3"),
        ]);
        assert_eq!(cookie(&sent, SESSION_COOKIE), Some("t=k"));
        assert_eq!(cookie(&sent, "c"), Some("3"));
        for missing in ["b", "session", "BH_SESSION", ""] {
            assert_eq!(cookie(&sent, missing), None, "{missing}");
        }
        assert_eq!(cookie(&HeaderMap::new(), "a"), None);
    }

    #[test]
    fn a_change_is_taken_from_the_own_page_only() {
        let check = |pairs: &[(&'static str, &str)]| {
            check_origin(Method::Post, &headers(pairs)).map_err(|no| no.status())
        };
        let host = ("host", "vms.example:8443");
        assert_eq!(check(&[host]), Ok(()));
        assert_eq!(
            check(&[host, ("origin", "https://vms.example:8443")]),
            Ok(())
        );
        assert_eq!(
            check(&[host, ("origin", "https://VMS.example:8443")]),
            Ok(())
        );
        for origin in [
            "http://vms.example:8443",
            "https://vms.example",
            "https://other.example",
            "https://vms.example:8443.other.example",
            "https://",
            "null",
            "",
        ] {
            assert_eq!(check(&[host, ("origin", origin)]), Err(403), "{origin}");
        }
        assert_eq!(check(&[("origin", "https://")]), Err(403));
    }

    #[test]
    fn only_a_change_has_the_rule() {
        let other = headers(&[("host", "a.example"), ("origin", "https://b.example")]);
        assert!(check_origin(Method::Get, &other).is_ok());
        for method in [Method::Post, Method::Put, Method::Delete] {
            assert!(check_origin(method, &other).is_err());
        }
    }

    #[test]
    fn only_a_user_route_needs_a_user() {
        assert!(check_user(Access::Open, None).is_ok());
        assert_eq!(check_user(Access::User, None).unwrap_err().status(), 401);
    }
}
