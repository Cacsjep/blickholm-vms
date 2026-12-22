//! What a handler gives back, and the headers every answer carries.

use bh_model::error::{ApiError, ModelError};
use http_body_util::Full;
use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, HeaderValue, X_CONTENT_TYPE_OPTIONS};
use serde::Serialize;

/// One answer: a status and JSON, or a status alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    status: u16,
    body: Bytes,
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
            allow: None,
        }
    }

    /// A refusal: `{ "error": "<sentence>" }` with a status from 400 to 599 (any other number
    /// becomes 500). The sentence is for the person who asked.
    pub fn error(status: u16, sentence: impl Into<String>) -> Self {
        let status = if (400..=599).contains(&status) {
            status
        } else {
            500
        };
        let refusal = ApiError {
            error: sentence.into(),
        };
        Self {
            status,
            body: serde_json::to_vec(&refusal).unwrap_or_default().into(),
            allow: None,
        }
    }

    pub(crate) fn method_not_allowed(allow: String) -> Self {
        let sentence = format!("This path does not take that method: it takes {allow}.");
        Self {
            allow: Some(allow),
            ..Self::error(405, sentence)
        }
    }

    /// The HTTP status.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The body as it is sent: JSON, or nothing.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    fn with_json<T: Serialize + ?Sized>(status: u16, value: &T) -> Self {
        match serde_json::to_vec(value) {
            Ok(json) => Self {
                status,
                body: json.into(),
                allow: None,
            },
            Err(broken) => {
                bh_log::error!("An answer could not be written as JSON: {broken}");
                Self::error(
                    500,
                    "The answer could not be written: see the log of the service.",
                )
            }
        }
    }

    pub(crate) fn into_http(self) -> hyper::Response<Full<Bytes>> {
        let has_body = !self.body.is_empty();
        let mut answer = hyper::Response::new(Full::new(self.body));
        *answer.status_mut() =
            StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let headers = answer.headers_mut();
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        if has_body {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        }
        if let Some(allow) = self.allow.and_then(|list| HeaderValue::try_from(list).ok()) {
            headers.insert(ALLOW, allow);
        }
        answer
    }
}

/// A broken rule of the data model is a 400 with the rule's sentence.
impl From<ModelError> for Response {
    fn from(broken: ModelError) -> Self {
        Self::error(400, ApiError::from(broken).error)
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
        let answer = Response::error(409, "No.");
        assert_eq!(
            (answer.status(), answer.body()),
            (409, &br#"{"error":"No."}"#[..])
        );
    }

    #[test]
    fn an_error_is_never_a_success() {
        for status in [0, 100, 200, 302, 600] {
            assert_eq!(Response::error(status, "No.").status(), 500, "{status}");
        }
    }

    #[test]
    fn a_broken_rule_is_a_400_with_its_sentence() {
        let answer = Response::from(ModelError::MissingRole);
        assert_eq!(answer.status(), 400);
        let refusal: ApiError = serde_json::from_slice(answer.body()).unwrap();
        assert_eq!(refusal.error, ModelError::MissingRole.to_string());
    }

    #[test]
    fn every_answer_carries_the_fixed_headers() {
        let answers = [
            Response::json(&1),
            Response::empty(),
            Response::error(404, "No."),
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
