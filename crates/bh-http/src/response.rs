//! What a handler gives back, and the headers every answer carries.

use bh_model::error::{ApiError, ModelError};
use http_body_util::Full;
use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::header::{
    ALLOW, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderName, HeaderValue, LOCATION,
    SET_COOKIE, WWW_AUTHENTICATE, X_CONTENT_TYPE_OPTIONS,
};
use serde::Serialize;

const JSON: &str = "application/json";

/// What a file of the page may load and who may show it in a frame.
const PAGE_POLICY: &str = "default-src 'self'; img-src 'self' data:; frame-ancestors 'none'";

/// One answer: a status and JSON or a file, or a status alone, and cookies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    status: u16,
    body: Bytes,
    content_type: Option<&'static str>,
    /// What only some answers carry. They go over the fixed headers of [`Self::into_http`].
    extra: Vec<(HeaderName, HeaderValue)>,
}

impl Response {
    /// 200 with this value as JSON.
    pub fn json<T: Serialize + ?Sized>(value: &T) -> Self {
        Self::with_json(200, value)
    }

    /// 201 with the created thing as JSON.
    pub fn created<T: Serialize + ?Sized>(value: &T) -> Self {
        Self::with_json(201, value)
    }

    /// 204, nothing to say.
    pub fn empty() -> Self {
        Self {
            status: 204,
            body: Bytes::new(),
            content_type: None,
            extra: Vec::new(),
        }
    }

    /// 202: it was taken, and there is no answer to it.
    pub fn accepted() -> Self {
        Self {
            status: 202,
            ..Self::empty()
        }
    }

    /// Another status for the same body.
    pub fn with_status(mut self, status: u16) -> Self {
        self.status = status;
        self
    }

    /// 401 for a caller who has to send a key as `Authorization: Bearer ...`.
    pub fn key_needed(error: ApiError) -> Self {
        Self::from_error(401, error)
            .with_header(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"))
    }

    /// 200 with these bytes, such as a part of the page.
    pub fn file(content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            body: body.into(),
            content_type: Some(content_type),
            extra: Vec::new(),
        }
    }

    /// A file of the page: a browser asks each time whether it is still the same.
    pub(crate) fn page_file(content_type: &'static str, body: Vec<u8>) -> Self {
        let mut answer = Self::file(content_type, body);
        answer.extra = vec![
            (CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (
                CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(PAGE_POLICY),
            ),
        ];
        answer
    }

    /// 303: the browser gets this address instead, which is a path or a whole address.
    pub fn redirect(to: &str) -> Self {
        let Ok(location) = HeaderValue::from_str(to) else {
            bh_log::error!("A redirect to {to:?} cannot be sent: it is not a valid address.");
            return Self::error(
                500,
                "http.answer_not_written",
                "The answer could not be written: see the log of the service.",
            );
        };
        Self {
            status: 303,
            body: Bytes::new(),
            content_type: None,
            extra: vec![(LOCATION, location)],
        }
    }

    /// Lets the browser keep a cookie for this long. Scripts do not see it, it goes over HTTPS
    /// only, and no page of another server makes the browser send it. A name or value with a
    /// character that a cookie cannot have is not sent, which the log says.
    pub fn with_cookie(mut self, name: &str, value: &str, max_age_seconds: u32) -> Self {
        let text = format!(
            "{name}={value}; Max-Age={max_age_seconds}; HttpOnly; Secure; SameSite=Strict; Path=/"
        );
        let good = !name.is_empty() && is_cookie_text(name) && is_cookie_text(value);
        match HeaderValue::from_str(&text) {
            Ok(mut cookie) if good => {
                // Keeps the token out of a log line that prints the answer.
                cookie.set_sensitive(true);
                self.extra.push((SET_COOKIE, cookie));
            }
            _ => bh_log::error!("The cookie {name:?} cannot be sent: it has a wrong character."),
        }
        self
    }

    /// Lets the browser forget a cookie.
    pub fn without_cookie(self, name: &str) -> Self {
        self.with_cookie(name, "", 0)
    }

    /// A refusal, see [`Response::from_error`]. The page shows its text for the code (such as
    /// `registration.refused`), and the English sentence when it has none.
    pub fn error(status: u16, code: &str, sentence: impl Into<String>) -> Self {
        Self::from_error(status, ApiError::new(code, sentence))
    }

    /// A refusal with a status from 400 to 599 (any other number becomes 500).
    pub fn from_error(status: u16, error: ApiError) -> Self {
        let status = if (400..=599).contains(&status) {
            status
        } else {
            500
        };
        Self {
            status,
            body: serde_json::to_vec(&error).unwrap_or_default().into(),
            content_type: Some(JSON),
            extra: Vec::new(),
        }
    }

    /// Adds a value that belongs to the code of a refusal, see [`ApiError::with`]. Any other
    /// answer stays as it is.
    pub fn with_value(mut self, name: &str, value: impl Into<String>) -> Self {
        // Only a refusal has such a status, and its body is always an `ApiError`.
        if self.status >= 400
            && let Ok(error) = serde_json::from_slice::<ApiError>(&self.body)
            && let Ok(json) = serde_json::to_vec(&error.with(name, value))
        {
            self.body = json.into();
        }
        self
    }

    pub(crate) fn method_not_allowed(allow: String) -> Self {
        let sentence = format!("This path does not take that method: it takes {allow}.");
        let mut refusal = Self::error(405, "http.method_not_allowed", sentence);
        refusal
            .extra
            .extend(HeaderValue::from_str(&allow).map(|list| (ALLOW, list)));
        refusal.with_value("allowed", allow)
    }

    /// 101: what follows on this connection is no longer HTTP.
    pub(crate) fn switched() -> Self {
        Self {
            status: 101,
            ..Self::empty()
        }
    }

    pub(crate) fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.extra.push((name, value));
        self
    }

    /// The HTTP status.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The body as it is sent: JSON, a file, or nothing.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    fn with_json<T: Serialize + ?Sized>(status: u16, value: &T) -> Self {
        match serde_json::to_vec(value) {
            Ok(json) => Self {
                status,
                body: json.into(),
                content_type: Some(JSON),
                extra: Vec::new(),
            },
            Err(broken) => {
                bh_log::error!("An answer could not be written as JSON: {broken}");
                Self::error(
                    500,
                    "http.answer_not_written",
                    "The answer could not be written: see the log of the service.",
                )
            }
        }
    }

    pub(crate) fn into_http(self) -> hyper::Response<Full<Bytes>> {
        let mut answer = hyper::Response::new(Full::new(self.body));
        *answer.status_mut() =
            StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let headers = answer.headers_mut();
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        if let Some(kind) = self
            .content_type
            .and_then(|kind| HeaderValue::from_str(kind).ok())
        {
            headers.insert(CONTENT_TYPE, kind);
        }
        for (name, value) in self.extra {
            // Each cookie is a header of its own.
            if name == SET_COOKIE {
                headers.append(name, value);
            } else {
                headers.insert(name, value);
            }
        }
        answer
    }
}

/// Letters, digits and signs, without those that end a value.
fn is_cookie_text(text: &str) -> bool {
    text.bytes()
        .all(|c| c.is_ascii_graphic() && !matches!(c, b';' | b',' | b'"' | b'\\' | b'='))
}

/// A broken rule of the data model is a 400 with the rule's code, values and sentence.
impl From<ModelError> for Response {
    fn from(broken: ModelError) -> Self {
        Self::from_error(400, broken.api_error())
    }
}

/// Lets a handler return `Result<Response, Response>` and use `?` for its refusals.
impl From<Result<Response, Response>> for Response {
    fn from(outcome: Result<Response, Response>) -> Self {
        match outcome {
            Ok(answer) | Err(answer) => answer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_its_status_and_body() {
        let answer = Response::json(&[1, 2]);
        assert_eq!((answer.status(), answer.body()), (200, &b"[1,2]"[..]));
        let answer = Response::created("x");
        assert_eq!((answer.status(), answer.body()), (201, &b"\"x\""[..]));
        let answer = Response::empty();
        assert_eq!((answer.status(), answer.body()), (204, &b""[..]));
        let answer = Response::accepted();
        assert_eq!((answer.status(), answer.body()), (202, &b""[..]));
        let answer = Response::key_needed(ApiError::new("a.b", "No."));
        assert_eq!(answer.status(), 401);
        let sent = answer.into_http();
        assert_eq!(sent.headers().get("www-authenticate").unwrap(), "Bearer");
        let answer = Response::error(409, "a.b", "No.");
        assert_eq!(
            (answer.status(), answer.body()),
            (409, &br#"{"code":"a.b","error":"No."}"#[..])
        );
    }

    #[test]
    fn an_error_is_never_a_success() {
        for status in [0, 100, 200, 302, 600] {
            let answer = Response::error(status, "a.b", "No.");
            assert_eq!(answer.status(), 500, "{status}");
        }
    }

    #[test]
    fn a_value_is_added_to_an_error_only() {
        let answer = Response::error(409, "a.b", "No.").with_value("name", "x");
        let expected = ApiError::new("a.b", "No.").with("name", "x");
        assert_eq!(answer, Response::from_error(409, expected));
        for answer in [Response::json(&1), Response::empty()] {
            assert_eq!(answer.clone().with_value("name", "x"), answer);
        }
    }

    #[test]
    fn a_file_has_its_own_content_type() {
        let answer = Response::file("text/css", b"a{}".to_vec());
        assert_eq!((answer.status(), answer.body()), (200, &b"a{}"[..]));
        let sent = answer.into_http();
        assert_eq!(sent.headers().get("content-type").unwrap(), "text/css");
    }

    #[test]
    fn a_file_of_the_page_may_load_only_from_here() {
        let sent = Response::page_file("text/html", b"<p>".to_vec()).into_http();
        let headers = sent.headers();
        assert_eq!(headers.get("cache-control").unwrap(), "no-cache");
        assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
        assert_eq!(
            headers.get("content-security-policy").unwrap(),
            "default-src 'self'; img-src 'self' data:; frame-ancestors 'none'"
        );
    }

    #[test]
    fn a_redirect_names_its_target() {
        let sent = Response::redirect("/ui/").into_http();
        assert_eq!(sent.status().as_u16(), 303);
        assert_eq!(sent.headers().get("location").unwrap(), "/ui/");
        assert_eq!(Response::redirect("/a\r\nX: y").status(), 500);
    }

    #[test]
    fn cookies_are_set_and_forgotten() {
        let answer = Response::empty()
            .with_cookie("one", "abc", 60)
            .without_cookie("two");
        assert!(!format!("{answer:?}").contains("abc"), "{answer:?}");
        let sent = answer.into_http();
        let cookies: Vec<&str> = sent
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|cookie| cookie.to_str().unwrap())
            .collect();
        assert_eq!(
            cookies,
            [
                "one=abc; Max-Age=60; HttpOnly; Secure; SameSite=Strict; Path=/",
                "two=; Max-Age=0; HttpOnly; Secure; SameSite=Strict; Path=/",
            ]
        );
    }

    #[test]
    fn a_cookie_cannot_bring_attributes_of_its_own() {
        for (name, value) in [
            ("a", "b; Domain=x"),
            ("a", "b\r\nX: y"),
            ("a=b", "c"),
            ("", "c"),
        ] {
            let answer = Response::empty().with_cookie(name, value, 60);
            assert_eq!(answer, Response::empty(), "{name:?} {value:?}");
        }
    }

    #[test]
    fn a_broken_rule_is_a_400_with_its_code() {
        let answer = Response::from(ModelError::MissingRole);
        assert_eq!(answer.status(), 400);
        let refusal: ApiError = serde_json::from_slice(answer.body()).unwrap();
        assert_eq!(refusal, ModelError::MissingRole.api_error());
    }

    #[test]
    fn every_answer_carries_the_fixed_headers() {
        let answers = [
            Response::json(&1),
            Response::empty(),
            Response::file("text/css", b"a{}".to_vec()),
            Response::error(404, "a.b", "No."),
            Response::method_not_allowed("GET, POST".to_owned()),
        ];
        for answer in answers {
            let (has_body, status) = (!answer.body().is_empty(), answer.status());
            let sent = answer.into_http();
            assert_eq!(sent.status().as_u16(), status);
            let headers = sent.headers();
            assert_eq!(headers.get("cache-control").unwrap(), "no-store");
            assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
            assert_eq!(headers.contains_key("content-type"), has_body);
            assert_eq!(headers.contains_key("allow"), status == 405);
        }
    }
}
