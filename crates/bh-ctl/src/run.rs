//! Calls the service and prints what came of it.

use std::io::{self, BufRead};
use std::time::Duration;

use bh_http::{LocalClient, LocalName, Method, RawAnswer};
use bh_model::error::ApiError;
use bh_node::{Status, service_name};
use tokio::time::{Instant, sleep, timeout};

use crate::arguments::{Call, Command, Password};
use crate::render::{self, Shown};
use crate::{exit, print, request};

const RESTART_LIMIT: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// Far longer than any password, so that an endless input ends.
const PASSWORD_BYTES: u64 = 4096;

/// Why a command did not do what was asked.
struct Failure {
    code: u8,
    error: ApiError,
    /// The body of the service, when it is the one that said no.
    body: Option<Vec<u8>>,
}

impl Failure {
    fn new(code: u8, error: ApiError) -> Self {
        Self {
            code,
            error,
            body: None,
        }
    }

    fn own(code: &str, sentence: String) -> Self {
        Self::new(exit::FAILED, ApiError::new(code, sentence))
    }
}

/// A good answer: its body as it came, and the lines for a person.
struct Done {
    body: Vec<u8>,
    shown: Shown,
}

/// Does the command and gives the exit code.
pub(crate) fn run(call: Call) -> u8 {
    let json = call.json;
    let done = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| {
            let sentence = format!("bh-ctl could not start its work ({error}): try again.");
            Failure::own("ctl.no_runtime", sentence)
        })
        .and_then(|runtime| {
            let command = prepared(call.command)?;
            let password = password(&command)?;
            let service = service_name(call.service);
            let client = LocalClient::new(LocalName::for_service(service));
            runtime.block_on(perform(&client, &command, password))
        });
    match done {
        Ok(done) => {
            if json {
                print_body(&done.body);
            } else {
                for line in &done.shown.lines {
                    print(io::stdout(), &render::printable(line));
                }
            }
            done.shown.code
        }
        Err(failure) => {
            let line = render::error_line(&failure.error);
            print(io::stderr(), &render::printable(&line));
            if failure.code == exit::NOT_ALLOWED {
                let advice = if cfg!(windows) {
                    "Run bh-ctl as administrator."
                } else {
                    "Run bh-ctl with sudo."
                };
                print(io::stderr(), advice);
            }
            if json {
                match failure.body {
                    Some(body) => print_body(&body),
                    None => {
                        if let Ok(body) = serde_json::to_vec(&failure.error) {
                            print_body(&body);
                        }
                    }
                }
            }
            failure.code
        }
    }
}

fn print_body(body: &[u8]) {
    print(io::stdout(), String::from_utf8_lossy(body).trim_end());
}

/// The path of a certificate is meant from where bh-ctl runs; the service runs elsewhere.
fn prepared(command: Command) -> Result<Command, Failure> {
    let Command::CertificateExchange { path, password } = command else {
        return Ok(command);
    };
    let whole = std::path::absolute(&path)
        .ok()
        .and_then(|whole| whole.into_os_string().into_string().ok())
        .ok_or_else(|| {
            let sentence = format!("{path:?} is not a usable path: give the whole path.");
            Failure::own("ctl.bad_path", sentence)
        })?;
    Ok(Command::CertificateExchange {
        path: whole,
        password,
    })
}

fn password(command: &Command) -> Result<Option<String>, Failure> {
    let wanted = match command {
        Command::DatabaseSet { password, .. } => Some(password),
        Command::CertificateExchange { password, .. } => password.as_ref(),
        _ => None,
    };
    match wanted {
        None => Ok(None),
        Some(Password::Given(secret)) => Ok(Some(secret.0.clone())),
        Some(Password::Stdin) => first_line(io::stdin().lock()).map(Some),
    }
}

/// The first line without its end.
fn first_line(input: impl BufRead) -> Result<String, Failure> {
    let refused = |reason: String| {
        let sentence = format!(
            "No password came from standard input ({reason}): pipe one line with it into bh-ctl."
        );
        Failure::own("ctl.no_password", sentence)
    };
    let mut line = String::new();
    let read = input
        .take(PASSWORD_BYTES)
        .read_line(&mut line)
        .map_err(|error| refused(error.to_string()))?;
    if read == 0 {
        return Err(refused("it is empty".to_owned()));
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

async fn perform(
    client: &LocalClient,
    command: &Command,
    password: Option<String>,
) -> Result<Done, Failure> {
    if let Command::Restart { wait: true } = command {
        return restart_and_wait(client).await;
    }
    let request = request::of(command, password).map_err(|error| {
        let sentence = format!("The request could not be written ({error}).");
        Failure::own("ctl.bad_request", sentence)
    })?;
    let answer = client
        .request(request.method, &request.path, request.body.as_deref())
        .await;
    let body = good(answer)?;
    let shown = render::answer(command, &body).map_err(|error| not_understood(&error))?;
    Ok(Done { body, shown })
}

/// The body of a good answer; anything else is why there is none.
fn good(answer: Result<RawAnswer, bh_http::ClientError>) -> Result<Vec<u8>, Failure> {
    let answer = answer.map_err(|error| Failure::new(exit::NO_ANSWER, error.api_error()))?;
    if (200..=299).contains(&answer.status) {
        return Ok(answer.body);
    }
    Err(refusal(answer.status, answer.body))
}

fn refusal(status: u16, body: Vec<u8>) -> Failure {
    let code = if status == 403 {
        exit::NOT_ALLOWED
    } else {
        exit::FAILED
    };
    match serde_json::from_slice(&body) {
        Ok(error) => Failure {
            code,
            error,
            body: Some(body),
        },
        Err(_) => {
            let sentence = format!("The service refused with status {status} and gave no reason.");
            let error =
                ApiError::new("client.refused", sentence).with("status", status.to_string());
            Failure::new(code, error)
        }
    }
}

fn not_understood(error: &serde_json::Error) -> Failure {
    let sentence = format!(
        "The answer of the service was not understood ({error}): check that bh-ctl and the \
         service have the same version."
    );
    Failure::own("ctl.bad_answer", sentence)
}

async fn status(client: &LocalClient) -> Result<(Status, Vec<u8>), Failure> {
    let body = good(client.request(Method::Get, request::STATUS, None).await)?;
    let status = serde_json::from_slice(&body).map_err(|error| not_understood(&error))?;
    Ok((status, body))
}

/// The restart is done when the status answers with another `running_since`.
async fn restart_and_wait(client: &LocalClient) -> Result<Done, Failure> {
    let (before, _) = status(client).await?;
    let command = Command::Restart { wait: false };
    let request = request::of(&command, None).map_err(|error| not_understood(&error))?;
    good(client.request(request.method, &request.path, None).await)?;
    let end = Instant::now() + RESTART_LIMIT;
    // Why the last look did not show the new run.
    let mut last = None;
    while Instant::now() < end {
        sleep(LOOK_EVERY).await;
        let left = end.saturating_duration_since(Instant::now());
        match timeout(left, status(client)).await {
            Ok(Ok((now, body))) if now.running_since != before.running_since => {
                let shown = Shown {
                    lines: vec!["restarted: yes".to_owned()],
                    code: exit::OK,
                };
                return Ok(Done { body, shown });
            }
            Ok(Ok(_)) => last = None,
            Ok(Err(failure)) => last = Some(failure),
            Err(_) => {}
        }
    }
    Err(not_restarted(last.map(|failure| failure.error)))
}

fn not_restarted(no_answer: Option<ApiError>) -> Failure {
    let seconds = RESTART_LIMIT.as_secs();
    match no_answer {
        Some(why) => {
            let sentence = format!(
                "The service did not come back within {seconds} seconds: {}",
                why.error
            );
            let error = ApiError::new("ctl.restart_not_back", sentence).with("reason", why.code);
            Failure::new(exit::NO_ANSWER, error)
        }
        None => {
            let sentence = format!(
                "The service did not restart within {seconds} seconds and still runs as before: \
                 see its log."
            );
            Failure::own("ctl.restart_not_done", sentence)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_keeps_sentence_code_and_body() {
        let body = br#"{"code":"http.administrator_needed","error":"No."}"#.to_vec();
        let failure = refusal(403, body.clone());
        assert_eq!(failure.code, exit::NOT_ALLOWED);
        assert_eq!(failure.body, Some(body));
        assert_eq!(
            render::error_line(&failure.error),
            "No. [http.administrator_needed]"
        );
        let failure = refusal(500, b"<html>".to_vec());
        assert_eq!((failure.code, failure.body), (exit::FAILED, None));
        assert_eq!(failure.error.code, "client.refused");
    }

    #[test]
    fn a_password_is_one_line() {
        let read = |input: &str| first_line(input.as_bytes()).ok();
        assert_eq!(read("pw 1\r\nmore\n").as_deref(), Some("pw 1"));
        assert_eq!(read("pw").as_deref(), Some("pw"));
        assert_eq!(read(""), None);
    }
}
