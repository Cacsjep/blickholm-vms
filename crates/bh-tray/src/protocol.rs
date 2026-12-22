//! What the page can reach: `bh://app/...` and nothing else. `/local/...` is passed to the service,
//! `/tray/...` is done here unless it names a file, and everything else is a file of the page.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, PoisonError, RwLock};

use bh_http::{ClientError, LocalClient, MAX_BODY, Method};
use bh_model::error::ApiError;
use bh_model::service::ServiceKind;
use serde::Serialize;
use wry::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderValue, X_CONTENT_TYPE_OPTIONS,
};
use wry::http::{Response, StatusCode, Uri};

use crate::app::Event;
use crate::texts::Texts;
use crate::{actions, files};

/// The scheme of the page and its host.
pub(crate) const SCHEME: &str = "bh";
pub(crate) const HOST: &str = "app";
pub(crate) const PAGE: &str = "bh://app/tray/index.html";

const JSON: &str = "application/json";

/// Only what comes from this origin, and pictures that are written into a style.
const POLICY: &str = "default-src 'self'; img-src 'self' data:; object-src 'none'; \
                      base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// What an answer to the page is made from.
pub(crate) struct Shared {
    pub(crate) service: ServiceKind,
    pub(crate) client: LocalClient,
    pub(crate) web_folder: PathBuf,
    /// Where the tray app keeps files of this user.
    pub(crate) user_folder: PathBuf,
    /// In the language the page chose last.
    pub(crate) texts: RwLock<Texts>,
    /// Set while a file dialog is open.
    pub(crate) choosing: AtomicBool,
    /// Tells the thread of the window system.
    pub(crate) tell: Box<dyn Fn(Event) + Send + Sync>,
}

impl Shared {
    pub(crate) fn texts(&self) -> Texts {
        self.texts
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn set_texts(&self, texts: Texts) {
        *self.texts.write().unwrap_or_else(PoisonError::into_inner) = texts;
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) content_type: &'static str,
    pub(crate) body: Vec<u8>,
}

/// Why the page gets something else than it asked for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) status: u16,
    pub(crate) error: ApiError,
}

impl Refusal {
    pub(crate) fn new(status: u16, error: ApiError) -> Self {
        Self { status, error }
    }
}

impl Answer {
    pub(crate) fn json<T: Serialize>(status: u16, value: &T) -> Self {
        match serde_json::to_vec(value) {
            Ok(body) => Self {
                status,
                content_type: JSON,
                body,
            },
            Err(error) => {
                bh_log::error!("An answer for the page could not be written: {error}");
                Self {
                    status: 500,
                    content_type: JSON,
                    body: Vec::new(),
                }
            }
        }
    }

    pub(crate) fn into_response(self) -> Response<Vec<u8>> {
        let mut response = Response::new(self.body);
        *response.status_mut() =
            StatusCode::from_u16(self.status).unwrap_or(StatusCode::BAD_GATEWAY);
        let headers = response.headers_mut();
        for (name, value) in [
            (CONTENT_TYPE, self.content_type),
            (CONTENT_SECURITY_POLICY, POLICY),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
            // An update must not show the page of the version before.
            (CACHE_CONTROL, "no-store"),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
        response
    }
}

impl From<Refusal> for Answer {
    fn from(refusal: Refusal) -> Self {
        Self::json(refusal.status, &refusal.error)
    }
}

/// Answers one request of the page.
pub(crate) async fn answer(
    shared: &Arc<Shared>,
    method: &wry::http::Method,
    uri: &Uri,
    body: Vec<u8>,
) -> Answer {
    route(shared, method.as_str(), uri, body)
        .await
        .unwrap_or_else(Answer::from)
}

async fn route(
    shared: &Arc<Shared>,
    method: &str,
    uri: &Uri,
    body: Vec<u8>,
) -> Result<Answer, Refusal> {
    let path = uri.path();
    if uri.host() != Some(HOST) {
        return Err(no_route(method, path));
    }
    if body.len() > MAX_BODY {
        return Err(Refusal::new(
            413,
            ApiError::new("tray.body_too_large", "The request is larger than 1 MiB."),
        ));
    }
    if path.starts_with("/local/") {
        let with_query = uri.path_and_query().map_or(path, |whole| whole.as_str());
        return pass_on(shared, method, with_query, &body).await;
    }
    if let Some(done) = actions::route(shared, method, path, &body).await {
        return done;
    }
    if method != "GET" {
        return Err(no_route(method, path));
    }
    let (shared, path) = (Arc::clone(shared), path.to_owned());
    blocking(move || files::read(&shared.web_folder, &path)).await?
}

fn no_route(method: &str, path: &str) -> Refusal {
    let sentence = format!("The tray app does not know {method} {path}.");
    let error = ApiError::new("tray.not_found", sentence)
        .with("method", method)
        .with("path", path);
    Refusal::new(404, error)
}

/// Passes a request to the service and its answer back, a refusal too.
async fn pass_on(
    shared: &Shared,
    method: &str,
    path: &str,
    body: &[u8],
) -> Result<Answer, Refusal> {
    let method = match method {
        "GET" => Method::Get,
        "POST" => Method::Post,
        "PUT" => Method::Put,
        "DELETE" => Method::Delete,
        other => return Err(no_route(other, path)),
    };
    let body = (!body.is_empty()).then_some(body);
    let answer = shared
        .client
        .request(method, path, body)
        .await
        .map_err(|error| unreachable(&error))?;
    Ok(Answer {
        status: answer.status,
        content_type: JSON,
        body: answer.body,
    })
}

/// No answer came from the service: 503 with the cause, its sentence and its code.
pub(crate) fn unreachable(error: &ClientError) -> Refusal {
    let cause = error.api_error();
    let sentence = format!("The service did not answer: {}", cause.error);
    let error = ApiError::new("tray.service_unreachable", sentence)
        .with("cause", cause.error)
        .with("cause_code", cause.code);
    Refusal::new(503, error)
}

/// Runs work that blocks apart from the threads that answer.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Refusal> {
    tokio::task::spawn_blocking(work).await.map_err(|ended| {
        bh_log::error!("Work for the page failed: {ended}");
        Refusal::new(
            500,
            ApiError::new(
                "tray.internal",
                "The tray app failed while it answered: see its log.",
            ),
        )
    })
}

/// Whether the window may show this address. On Windows the web view knows `bh://app/` as
/// `https://bh.app/`.
pub(crate) fn is_own_page(url: &str) -> bool {
    let own = if cfg!(windows) {
        "https://bh.app/"
    } else {
        "bh://app/"
    };
    url.starts_with(own)
}

#[cfg(test)]
pub(crate) mod tests {
    use bh_http::LocalName;
    use serde_json::Value;

    use super::*;
    use crate::texts::Language;

    /// For a service that does not run.
    pub(crate) fn shared() -> Arc<Shared> {
        let name = if cfg!(windows) {
            r"\\.\pipe\bh-tray-test-nobody"
        } else {
            "/nonexistent/bh-tray-test.sock"
        };
        Arc::new(Shared {
            service: ServiceKind::Recording,
            client: LocalClient::new(LocalName::at(name)),
            web_folder: "nonexistent".into(),
            // A file stands where the folder should be, so nothing can be kept.
            user_folder: std::env::current_exe().unwrap(),
            texts: RwLock::new(Texts::load("nonexistent".as_ref(), Language::En)),
            choosing: AtomicBool::new(false),
            tell: Box::new(|_| {}),
        })
    }

    pub(crate) async fn ask(method: &str, uri: &str, body: &str) -> (u16, Value) {
        let method = method.parse().unwrap();
        let uri = uri.parse().unwrap();
        let answer = answer(&shared(), &method, &uri, body.into()).await;
        let json = serde_json::from_slice(&answer.body).unwrap();
        (answer.status, json)
    }

    #[test]
    fn a_failed_call_becomes_a_503_with_its_cause() {
        let error = ClientError::Unreachable {
            to: "the pipe".to_owned(),
            reason: "not found".to_owned(),
        };
        let refusal = unreachable(&error);
        assert_eq!(refusal.status, 503);
        assert_eq!(refusal.error.code, "tray.service_unreachable");
        assert_eq!(refusal.error.values["cause"], error.to_string());
        assert_eq!(refusal.error.values["cause_code"], "client.unreachable");
        assert!(refusal.error.error.contains("not found"));
    }

    #[tokio::test]
    async fn local_paths_go_to_the_service_and_the_rest_does_not() {
        let (status, json) = ask("GET", "bh://app/local/log?lines=5", "").await;
        assert_eq!(
            (status, &json["code"]),
            (503, &"tray.service_unreachable".into())
        );
        for (method, uri) in [
            ("PATCH", "bh://app/local/status"),
            ("POST", "bh://app/tray/index.html"),
            ("GET", "bh://other/local/status"),
        ] {
            let (status, json) = ask(method, uri, "").await;
            assert_eq!(
                (status, &json["code"]),
                (404, &"tray.not_found".into()),
                "{uri}"
            );
        }
        let (status, json) = ask("GET", "bh://app/tray/index.html", "").await;
        assert_eq!((status, &json["code"]), (500, &"tray.no_web_folder".into()));
    }

    #[tokio::test]
    async fn a_body_has_an_upper_end() {
        let body = "x".repeat(MAX_BODY + 1);
        let (status, _) = ask("POST", "bh://app/local/restart", &body).await;
        assert_eq!(status, 413);
    }

    #[test]
    fn every_answer_carries_the_policy() {
        let response = Answer::json(200, &1).into_response();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()[CONTENT_TYPE], JSON);
        assert_eq!(response.headers()[CONTENT_SECURITY_POLICY], POLICY);
    }

    #[test]
    fn only_the_own_origin_may_be_shown() {
        let own = if cfg!(windows) {
            "https://bh.app/tray/index.html#restart"
        } else {
            "bh://app/tray/index.html#restart"
        };
        assert!(is_own_page(own));
        for other in [
            "https://vms.example/",
            "https://bh.app.vms.example/",
            "bh://apple/",
            "file:///a.html",
            "about:blank",
        ] {
            assert!(!is_own_page(other), "{other}");
        }
    }
}
