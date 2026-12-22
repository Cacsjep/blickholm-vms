//! The headers that turn a request into a WebSocket (RFC 6455 section 4), checked on both sides.

use bh_ws::{base64, is_key};
use hyper::HeaderMap;
use hyper::header::{
    CONNECTION, HeaderName, HeaderValue, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_EXTENSIONS,
    SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_PROTOCOL, SEC_WEBSOCKET_VERSION, UPGRADE,
};
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};

use crate::response::Response;

const VERSION: &str = "13";
/// Fixed by the RFC.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// What the server answers to this key.
fn accept_for(key: &str) -> String {
    let both = format!("{key}{GUID}");
    base64(digest(&SHA1_FOR_LEGACY_USE_ONLY, both.as_bytes()).as_ref())
}

/// Whether a header that is a list has this entry, in any case.
fn lists(headers: &HeaderMap, name: HeaderName, entry: &str) -> bool {
    headers
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|known| known.trim().eq_ignore_ascii_case(entry))
}

/// The answer 101 to a request that asks for a WebSocket, or the refusal.
pub(super) fn answer(headers: &HeaderMap) -> Result<Response, Response> {
    let version = headers.get(SEC_WEBSOCKET_VERSION);
    if !lists(headers, UPGRADE, "websocket")
        || !lists(headers, CONNECTION, "upgrade")
        || version.is_none_or(|version| version != VERSION)
    {
        let sentence = "This path is a WebSocket of version 13: open it as one.";
        return Err(Response::error(426, "http.websocket_needed", sentence)
            .with_header(UPGRADE, HeaderValue::from_static("websocket"))
            .with_header(CONNECTION, HeaderValue::from_static("Upgrade"))
            .with_header(SEC_WEBSOCKET_VERSION, HeaderValue::from_static(VERSION)));
    }
    let mut keys = headers.get_all(SEC_WEBSOCKET_KEY).iter();
    let key = match (keys.next().map(HeaderValue::to_str), keys.next()) {
        (Some(Ok(key)), None) if is_key(key) => key,
        _ => return Err(bad_key()),
    };
    let accept = HeaderValue::from_str(&accept_for(key)).map_err(|_| bad_key())?;
    Ok(Response::switched()
        .with_header(UPGRADE, HeaderValue::from_static("websocket"))
        .with_header(CONNECTION, HeaderValue::from_static("Upgrade"))
        .with_header(SEC_WEBSOCKET_ACCEPT, accept))
}

fn bad_key() -> Response {
    Response::error(
        400,
        "http.bad_websocket_key",
        "The key of the WebSocket request is missing or not valid.",
    )
}

/// Adds what asks for a WebSocket. `nonce` is random and used once. Returns the key for
/// [`check`].
pub(crate) fn ask(headers: &mut HeaderMap, nonce: [u8; 16]) -> Option<String> {
    let key = base64(&nonce);
    headers.insert(SEC_WEBSOCKET_KEY, HeaderValue::from_str(&key).ok()?);
    headers.insert(UPGRADE, HeaderValue::from_static("websocket"));
    headers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(SEC_WEBSOCKET_VERSION, HeaderValue::from_static(VERSION));
    Some(key)
}

/// Whether the headers of a 101 answer the request with this key. The error says what is wrong.
pub(crate) fn check(headers: &HeaderMap, key: &str) -> Result<(), &'static str> {
    if !lists(headers, UPGRADE, "websocket") || !lists(headers, CONNECTION, "upgrade") {
        return Err("it changed to something that is not a WebSocket");
    }
    let accept = accept_for(key);
    if headers
        .get(SEC_WEBSOCKET_ACCEPT)
        .is_none_or(|sent| sent != accept.as_str())
    {
        return Err("it answered another WebSocket key");
    }
    if headers.contains_key(SEC_WEBSOCKET_EXTENSIONS)
        || headers.contains_key(SEC_WEBSOCKET_PROTOCOL)
    {
        return Err("it chose an extension or a protocol nobody offered");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, value.parse().unwrap());
        }
        headers
    }

    #[test]
    fn the_answer_is_that_of_the_rfc() {
        assert_eq!(base64(b"the sample nonce"), KEY);
        assert_eq!(accept_for(KEY), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn only_a_whole_request_is_answered() {
        let status = |pairs: &[(&'static str, &str)]| match answer(&headers(pairs)) {
            Ok(answer) | Err(answer) => answer.status(),
        };
        let up = ("upgrade", "WebSocket");
        let connection = ("connection", "keep-alive, Upgrade");
        let version = ("sec-websocket-version", "13");
        let key = ("sec-websocket-key", KEY);
        assert_eq!(status(&[up, connection, version, key]), 101);
        assert_eq!(status(&[]), 426);
        assert_eq!(status(&[connection, version, key]), 426);
        assert_eq!(status(&[up, version, key]), 426);
        assert_eq!(status(&[up, connection, key]), 426);
        let old = ("sec-websocket-version", "8");
        assert_eq!(status(&[up, connection, old, key]), 426);
        assert_eq!(status(&[up, connection, version]), 400);
        assert_eq!(status(&[up, connection, version, key, key]), 400);
        let short = ("sec-websocket-key", "dGhl");
        assert_eq!(status(&[up, connection, version, short]), 400);
    }

    #[test]
    fn both_sides_understand_each_other() {
        let mut asked = HeaderMap::new();
        let key = ask(&mut asked, *b"the sample nonce").unwrap();
        let answer = answer(&asked).unwrap().into_http();
        assert_eq!(check(answer.headers(), &key), Ok(()));
        assert!(check(answer.headers(), "other").is_err());
        assert!(check(&HeaderMap::new(), &key).is_err());
        let mut more = answer.headers().clone();
        more.insert("sec-websocket-protocol", "x".parse().unwrap());
        assert!(check(&more, &key).is_err());
    }
}
