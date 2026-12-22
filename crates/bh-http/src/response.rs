//! What a handler gives back, and the headers every answer carries.

use bh_model::error::{ApiError, ModelError};
use http_body_util::Full;
use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, HeaderValue, X_CONTENT_TYPE_OPTIONS};
use serde::Serialize;

const JSON: &str = "application/json";

/// One answer: a status and JSON or a file, or a status alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    status: u16,
    body: Bytes,
    content_type: Option<&'static str>,
    /// The methods a 405 names.
    allow: Option<String>,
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
            allow: None,
        }
    }

    /// 200 with these bytes, such as a part of the page.
    pub fn file(content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            body: body.into(),
            content_type: Some(content_type),
            allow: None,
        }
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
            allow: None,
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
        let refusal = Self::error(405, "http.method_not_allowed", sentence);
        Self {
            allow: Some(allow.clone()),
            ..refusal.with_value("allowed", allow)
        }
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
                allow: None,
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
        if let Some(allow) = self.allow.and_then(|list| HeaderValue::try_from(list).ok()) {
            headers.insert(ALLOW, allow);
        }
        answer
    }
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
