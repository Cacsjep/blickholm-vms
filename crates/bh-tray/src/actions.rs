//! What the tray app itself does for the page, under `/tray/`.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bh_model::error::ApiError;
use bh_node::service_name;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::app::Event;
use crate::protocol::{Answer, Refusal, Shared, blocking};
use crate::system;
use crate::texts::{Language, Texts};

/// The answer of `GET /tray/context`.
#[derive(Serialize)]
struct Context {
    service: &'static str,
    /// Whether the service lets this process use the routes for administrators.
    administrator: bool,
    version: &'static str,
    /// The language of the menu and the messages.
    lang: Language,
    /// `light` or `dark`, as the taskbar is.
    system_theme: &'static str,
}

/// The body of `POST /tray/language`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChosenLanguage {
    lang: Language,
}

/// The body of `POST /tray/choose-file`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    kind: ChoiceKind,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ChoiceKind {
    Certificate,
}

/// The answer of `POST /tray/choose-file`; without a path when the person cancelled.
#[derive(Serialize)]
struct Chosen {
    path: Option<String>,
}

/// An empty JSON object, for what was done and has nothing to say.
#[derive(Serialize)]
struct Done {}

/// Does what the path names, or gives nothing when it names no action.
pub(crate) async fn route(
    shared: &Arc<Shared>,
    method: &str,
    path: &str,
    body: &[u8],
) -> Option<Result<Answer, Refusal>> {
    Some(match (method, path) {
        ("GET", "/tray/context") => context(shared).await,
        ("POST", "/tray/language") => set_language(shared, body).await,
        ("POST", "/tray/choose-file") => choose_file(shared, body).await,
        ("POST", "/tray/open-log") => open_log(shared).await,
        ("POST", "/tray/open-page") => Err(Refusal::new(
            404,
            ApiError::new(
                "tray.no_page_yet",
                "The web page of the server does not exist yet: this version is set up in the \
                 tray app only.",
            ),
        )),
        ("POST", "/tray/elevate") => elevate(shared).await,
        _ => return None,
    })
}

async fn context(shared: &Shared) -> Result<Answer, Refusal> {
    let (administrator, is_light) =
        blocking(|| (system::is_administrator(), system::is_taskbar_light())).await?;
    Ok(Answer::json(
        200,
        &Context {
            service: service_name(shared.service),
            administrator,
            version: env!("CARGO_PKG_VERSION"),
            lang: shared.texts().language,
            system_theme: if is_light { "light" } else { "dark" },
        },
    ))
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Refusal> {
    serde_json::from_slice(body).map_err(|error| {
        let sentence = format!("The request of the page was not understood ({error}).");
        let error = ApiError::new("tray.bad_request", sentence).with("reason", error.to_string());
        Refusal::new(400, error)
    })
}

/// Takes the language into use at once and keeps it for the next start.
async fn set_language(shared: &Arc<Shared>, body: &[u8]) -> Result<Answer, Refusal> {
    let ChosenLanguage { lang } = parse(body)?;
    let worker = Arc::clone(shared);
    let saved = blocking(move || {
        worker.set_texts(Texts::load(&worker.web_folder, lang));
        lang.save(&worker.user_folder)
    })
    .await?;
    (shared.tell)(Event::Language);
    saved.map_err(|error| {
        let sentence = format!(
            "The language is in use, but could not be kept for the next start ({error}): check \
             the folder {}.",
            shared.user_folder.display()
        );
        let error = ApiError::new("tray.language_not_kept", sentence)
            .with("folder", shared.user_folder.display().to_string())
            .with("reason", error.to_string());
        Refusal::new(500, error)
    })?;
    Ok(Answer::json(200, &Done {}))
}

async fn choose_file(shared: &Arc<Shared>, body: &[u8]) -> Result<Answer, Refusal> {
    let Choice {
        kind: ChoiceKind::Certificate,
    } = parse(body)?;
    if shared.choosing.swap(true, Ordering::AcqRel) {
        return Err(Refusal::new(
            409,
            ApiError::new(
                "tray.dialog_open",
                "A window to choose a file is already open: use that one or close it.",
            ),
        ));
    }
    let chosen = blocking(system::choose_certificate).await;
    shared.choosing.store(false, Ordering::Release);
    let path = chosen??
        .map(|path| {
            path.into_os_string().into_string().map_err(|path| {
                let path = path.to_string_lossy().into_owned();
                let sentence = format!(
                    "The path {path} has characters that cannot be passed on: rename the file or \
                     its folder."
                );
                Refusal::new(
                    400,
                    ApiError::new("tray.path_unreadable", sentence).with("path", path),
                )
            })
        })
        .transpose()?;
    Ok(Answer::json(200, &Chosen { path }))
}

async fn open_log(shared: &Shared) -> Result<Answer, Refusal> {
    let folder = bh_config::places(shared.service).log_folder;
    blocking(move || open_folder(&folder)).await??;
    Ok(Answer::json(200, &Done {}))
}

/// Shows a folder in the file manager. It blocks for a moment.
pub(crate) fn open_folder(folder: &Path) -> Result<(), Refusal> {
    let refusal = |status, code: &str, reason: String| {
        let shown = folder.display().to_string();
        let sentence = format!("The folder {shown} could not be opened: {reason}.");
        let error = ApiError::new(code, sentence)
            .with("folder", shown)
            .with("reason", reason);
        Refusal::new(status, error)
    };
    match std::fs::metadata(folder) {
        Ok(found) if found.is_dir() => {}
        Ok(_) => {
            let reason = "it is not a folder".to_owned();
            return Err(refusal(404, "tray.no_log_folder", reason));
        }
        Err(error) => return Err(refusal(404, "tray.no_log_folder", error.to_string())),
    }
    system::open_folder(folder).map_err(|error| refusal(500, "tray.open_failed", error.to_string()))
}

async fn elevate(shared: &Shared) -> Result<Answer, Refusal> {
    let service = service_name(shared.service);
    blocking(move || system::elevate(service)).await??;
    bh_log::info!("The tray app starts again with administrator rights.");
    (shared.tell)(Event::Exit);
    Ok(Answer::json(200, &Done {}))
}

#[cfg(test)]
mod tests {
    use crate::protocol::tests::{ask, shared};
    use crate::texts::Language;

    #[tokio::test]
    async fn the_page_learns_whom_it_serves() {
        let (status, json) = ask("GET", "bh://app/tray/context", "").await;
        assert_eq!(status, 200);
        assert_eq!(json["service"], "recording");
        assert_eq!(json["version"], env!("CARGO_PKG_VERSION"));
        assert!(json["administrator"].is_boolean());
        assert_eq!(json["lang"], "en");
        assert!(["dark", "light"].contains(&json["system_theme"].as_str().unwrap()));
    }

    #[tokio::test]
    async fn a_language_is_in_use_also_when_it_cannot_be_kept() {
        let shared = shared();
        let ask = async |body: &str| {
            let done = super::set_language(&shared, body.as_bytes()).await;
            done.unwrap_err().error.code
        };
        assert_eq!(ask(r#"{"lang":"fr"}"#).await, "tray.bad_request");
        assert_eq!(shared.texts().language, Language::En);
        assert_eq!(ask(r#"{"lang":"de"}"#).await, "tray.language_not_kept");
        assert_eq!(shared.texts().language, Language::De);
    }

    #[tokio::test]
    async fn only_known_kinds_of_file_can_be_chosen() {
        for body in [
            "",
            "{}",
            r#"{"kind":"video"}"#,
            r#"{"kind":"certificate","x":1}"#,
        ] {
            let (status, json) = ask("POST", "bh://app/tray/choose-file", body).await;
            assert_eq!((status, &json["code"]), (400, &"tray.bad_request".into()));
        }
    }

    #[tokio::test]
    async fn there_is_no_page_yet() {
        let (status, json) = ask("POST", "bh://app/tray/open-page", "").await;
        assert_eq!((status, &json["code"]), (404, &"tray.no_page_yet".into()));
    }

    #[test]
    fn a_missing_folder_is_named() {
        let refusal = super::open_folder("nonexistent-folder".as_ref()).unwrap_err();
        assert_eq!(refusal.error.code, "tray.no_log_folder");
        assert!(refusal.error.error.contains("nonexistent-folder"));
    }
}
