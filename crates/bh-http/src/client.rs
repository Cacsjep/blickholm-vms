//! The two clients: one over HTTPS to another server, one over the local channel.

mod error;

use std::time::Duration;

use bh_model::error::{ApiError, is_code};
use bh_model::fingerprint::Fingerprint;
use bh_tls::{Connector, TlsStream, Trust};
use http_body_util::Full;
use hyper::body::Bytes;
use hyper::client::conn::http1;
use hyper::header::{ACCEPT, CONTENT_TYPE, HOST};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::adapter::{BodyError, Stream, read_body};
use crate::local::{LocalName, system};

pub use error::ClientError;

/// Finding the address, connecting and the TLS handshake together.
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
const CALL_LIMIT: Duration = Duration::from_secs(30);

/// Calls other servers over HTTPS and shows them this server's certificate. One connection for
/// each call; redirects are not followed.
#[derive(Clone)]
pub struct Client {
    connector: Connector,
}

impl Client {
    /// A client that shows the certificate of this connector.
    pub fn new(connector: Connector) -> Self {
        Self { connector }
    }

    /// Asks for a value. `addr` is `host:port`, `path` starts with a slash and is percent
    /// encoded. An empty answer reads as JSON `null`, so `()` fits it. The fingerprint is that
    /// of the certificate the server showed, to be stored after a first contact.
    pub async fn get_json<T: DeserializeOwned>(
        &self,
        addr: &str,
        path: &str,
        trust: &Trust,
    ) -> Result<(T, Fingerprint), ClientError> {
        let (body, shown) = self.call(Call::get(addr, addr, path), trust).await?;
        Ok((read_json(addr, &body)?, shown))
    }

    /// Sends a value and reads the answer; otherwise like [`Client::get_json`].
    pub async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        addr: &str,
        path: &str,
        body: &B,
        trust: &Trust,
    ) -> Result<(T, Fingerprint), ClientError> {
        let call = Call::post(addr, addr, path, body)?;
        let (body, shown) = self.call(call, trust).await?;
        Ok((read_json(addr, &body)?, shown))
    }

    async fn call(
        &self,
        call: Call<'_>,
        trust: &Trust,
    ) -> Result<(Bytes, Fingerprint), ClientError> {
        let to = call.to;
        within(CALL_LIMIT, to, true, async {
            let (stream, shown) = within(CONNECT_LIMIT, to, false, self.connect(to, trust)).await?;
            Ok((exchange(stream, call).await?, shown))
        })
        .await
    }

    async fn connect(
        &self,
        addr: &str,
        trust: &Trust,
    ) -> Result<(TlsStream, Fingerprint), ClientError> {
        let tcp = TcpStream::connect(addr)
            .await
            .map_err(|error| unreachable(addr, &error))?;
        // A request is small and written whole; waiting to fill a packet only delays it.
        let _ = tcp.set_nodelay(true);
        self.connector
            .connect(tcp, trust)
            .await
            .map_err(|error| ClientError::Tls {
                to: addr.to_owned(),
                error: Box::new(error),
            })
    }
}

/// Calls a service on the same computer over its local channel.
#[derive(Debug, Clone)]
pub struct LocalClient {
    name: LocalName,
}

impl LocalClient {
    /// A client for this channel. Nothing is opened before the first call.
    pub fn new(name: LocalName) -> Self {
        Self { name }
    }

    /// Asks for a value. `path` starts with a slash and is percent encoded. An empty answer
    /// reads as JSON `null`, so `()` fits it.
    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        let to = self.name.to_string();
        let body = self.call(Call::get(&to, "localhost", path)).await?;
        read_json(&to, &body)
    }

    /// Sends a value and reads the answer; otherwise like [`LocalClient::get_json`].
    pub async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let to = self.name.to_string();
        let call = Call::post(&to, "localhost", path, body)?;
        let body = self.call(call).await?;
        read_json(&to, &body)
    }

    /// Replaces a value and reads the answer; otherwise like [`LocalClient::get_json`].
    pub async fn put_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let to = self.name.to_string();
        let mut call = Call::post(&to, "localhost", path, body)?;
        call.method = hyper::Method::PUT;
        let body = self.call(call).await?;
        read_json(&to, &body)
    }

    /// Removes something and reads the answer; otherwise like [`LocalClient::get_json`].
    pub async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        let to = self.name.to_string();
        let mut call = Call::get(&to, "localhost", path);
        call.method = hyper::Method::DELETE;
        let body = self.call(call).await?;
        read_json(&to, &body)
    }

    async fn call(&self, call: Call<'_>) -> Result<Bytes, ClientError> {
        let to = call.to;
        within(CALL_LIMIT, to, true, async {
            let connecting = async {
                system::connect(self.name.path())
                    .await
                    .map_err(|error| unreachable(to, &error))
            };
            let stream = within(CONNECT_LIMIT, to, false, connecting).await?;
            exchange(stream, call).await
        })
        .await
    }
}

/// One request, whatever carries it.
struct Call<'a> {
    method: hyper::Method,
    /// Who is called, as an error names it.
    to: &'a str,
    /// The `Host` header.
    host: &'a str,
    path: &'a str,
    /// The JSON that is sent, if any.
    body: Option<Vec<u8>>,
}

impl<'a> Call<'a> {
    fn get(to: &'a str, host: &'a str, path: &'a str) -> Self {
        Self {
            method: hyper::Method::GET,
            to,
            host,
            path,
            body: None,
        }
    }

    fn post<B: Serialize + ?Sized>(
        to: &'a str,
        host: &'a str,
        path: &'a str,
        body: &B,
    ) -> Result<Self, ClientError> {
        let json = serde_json::to_vec(body).map_err(|error| ClientError::BadRequest {
            reason: error.to_string(),
        })?;
        Ok(Self {
            method: hyper::Method::POST,
            to,
            host,
            path,
            body: Some(json),
        })
    }

    fn into_http(self) -> Result<hyper::Request<Full<Bytes>>, ClientError> {
        if !self.path.starts_with('/') {
            return Err(ClientError::BadRequest {
                reason: "the path does not start with a slash".to_owned(),
            });
        }
        let request = hyper::Request::builder()
            .method(self.method)
            .uri(self.path)
            .header(HOST, self.host)
            .header(ACCEPT, "application/json");
        let request = match self.body {
            Some(json) => request
                .header(CONTENT_TYPE, "application/json")
                .body(Full::new(Bytes::from(json))),
            None => request.body(Full::default()),
        };
        request.map_err(|error| ClientError::BadRequest {
            reason: error.to_string(),
        })
    }
}

/// `connected` says which step has this limit: connecting, or the call as a whole. Connecting has
/// the shorter one, so what is late in the whole call is the answer.
async fn within<T>(
    limit: Duration,
    to: &str,
    connected: bool,
    work: impl Future<Output = Result<T, ClientError>>,
) -> Result<T, ClientError> {
    match timeout(limit, work).await {
        Ok(done) => done,
        Err(_) => Err(ClientError::TimedOut {
            to: to.to_owned(),
            connected,
        }),
    }
}

fn unreachable(to: &str, error: &std::io::Error) -> ClientError {
    ClientError::Unreachable {
        to: to.to_owned(),
        reason: error.to_string(),
    }
}

/// Sends the request over a fresh connection and returns the body of a good answer.
async fn exchange<S>(stream: S, call: Call<'_>) -> Result<Bytes, ClientError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let to = call.to;
    let broken = |error: hyper::Error| ClientError::Broken {
        to: to.to_owned(),
        // `hyper` keeps what the system said apart from its own text.
        reason: match std::error::Error::source(&error) {
            Some(cause) => format!("{error}: {cause}"),
            None => error.to_string(),
        },
    };
    let request = call.into_http()?;
    let (mut sender, connection) = http1::handshake(Stream::new(stream))
        .await
        .map_err(broken)?;
    // A set, because dropping it at the end of the call closes the connection.
    let mut driver = JoinSet::new();
    driver.spawn(async move {
        // What goes wrong here is also what the request below reports.
        let _ = connection.await;
    });
    let (head, mut body) = sender
        .send_request(request)
        .await
        .map_err(broken)?
        .into_parts();
    let body = match read_body(&mut body).await {
        Ok(body) => body,
        Err(BodyError::TooLarge) => return Err(ClientError::TooLarge { to: to.to_owned() }),
        Err(BodyError::Broken(error)) => return Err(broken(error)),
    };
    accepted(head.status.as_u16(), body)
}

/// Lets the body of a good answer through and turns any other one into its refusal.
fn accepted(status: u16, body: Bytes) -> Result<Bytes, ClientError> {
    if (200..=299).contains(&status) {
        return Ok(body);
    }
    let error = match serde_json::from_slice::<ApiError>(&body) {
        Ok(refusal) => bounded(refusal),
        Err(_) => ApiError::new("", "it gave no reason."),
    };
    Err(ClientError::Refused { status, error })
}

/// The other side chooses every length, and the refusal goes to a screen and a log.
fn bounded(refusal: ApiError) -> ApiError {
    let code = if is_code(&refusal.code) {
        refusal.code.as_str()
    } else {
        ""
    };
    let sentence: String = refusal.error.chars().take(1000).collect();
    let mut kept = ApiError::new(code, sentence);
    for (name, value) in refusal.values {
        if name.len() <= 100 {
            kept = kept.with(&name, value);
        }
    }
    kept
}

fn read_json<T: DeserializeOwned>(to: &str, body: &[u8]) -> Result<T, ClientError> {
    let body = if body.is_empty() { &b"null"[..] } else { body };
    serde_json::from_slice(body).map_err(|error| ClientError::BadAnswer {
        to: to.to_owned(),
        // The text can repeat a value of the answer.
        reason: error.to_string().chars().take(200).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_status_from_200_to_299_is_an_answer() {
        assert!(accepted(200, Bytes::new()).is_ok());
        assert!(accepted(204, Bytes::new()).is_ok());
        for status in [101, 199, 300, 302, 404, 500] {
            assert!(accepted(status, Bytes::new()).is_err(), "{status}");
        }
    }

    #[test]
    fn a_refusal_keeps_the_sentence_of_the_other_side() {
        let body = Bytes::from_static(br#"{"error":"Not today."}"#);
        let refusal = accepted(409, body).unwrap_err().to_string();
        assert_eq!(
            refusal,
            "The request was refused with status 409: Not today."
        );
        let refusal = accepted(502, Bytes::from_static(b"<html>")).unwrap_err();
        assert!(refusal.to_string().ends_with("it gave no reason."));
    }

    #[test]
    fn a_refusal_keeps_code_and_values_within_limits() {
        let read = |sent: &ApiError| {
            let body = serde_json::to_vec(sent).unwrap();
            match accepted(409, body.into()) {
                Err(ClientError::Refused { error, .. }) => error,
                other => panic!("not refused: {other:?}"),
            }
        };
        let good = ApiError::new("registration.refused", "No.").with("name", "rec-01");
        assert_eq!(read(&good), good);

        let mut large = ApiError::new("<b>", "x".repeat(5000));
        for number in 0..50 {
            large.values.insert(format!("v{number}"), "x".repeat(5000));
        }
        large.values.insert("a".repeat(5000), String::new());
        let kept = read(&large);
        assert_eq!(kept.code, "");
        assert_eq!(kept.error.len(), 1000);
        assert_eq!(kept.values.len(), 16);
        assert!(kept.values.iter().all(|(n, v)| n.len() + v.len() < 300));
    }

    #[tokio::test]
    async fn a_time_limit_says_which_step_was_late() {
        for (connected, code) in [
            (false, "client.connect_timed_out"),
            (true, "client.timed_out"),
        ] {
            let late = std::future::pending::<Result<(), ClientError>>();
            let error = within(Duration::ZERO, "x", connected, late).await;
            assert_eq!(error.unwrap_err().api_error().code, code);
        }
    }

    #[test]
    fn an_empty_answer_fits_the_unit() {
        read_json::<()>("x", b"").unwrap();
        assert_eq!(read_json::<Option<u8>>("x", b"").unwrap(), None);
        assert!(read_json::<u8>("x", b"").is_err());
    }

    #[test]
    fn a_path_that_is_not_one_is_not_sent() {
        for path in ["", "a", "http://other.example/", "/a b", "/a\r\nX: y"] {
            let made = Call::get("x", "x", path).into_http();
            assert!(
                matches!(made, Err(ClientError::BadRequest { .. })),
                "{path:?}"
            );
        }
        let made = Call::post("x", "x.example:1", "/a?b=c", &1).unwrap();
        let made = made.into_http().unwrap();
        assert_eq!(made.method().as_str(), "POST");
        assert_eq!(made.headers().get("host").unwrap(), "x.example:1");
    }

    #[tokio::test]
    async fn a_put_and_a_delete_reach_their_routes() {
        use crate::{Access, Method, Request, Response, Router, serve_local};

        async fn echo(request: Request) -> Result<Response, Response> {
            Ok(Response::json(&request.json::<u8>()?))
        }
        async fn nothing(_: Request) -> Response {
            Response::empty()
        }

        let file = format!("bh-http-client-{}", std::process::id());
        let name = if cfg!(windows) {
            LocalName::at(format!(r"\\.\pipe\{file}"))
        } else {
            LocalName::at(std::env::temp_dir().join(format!("{file}.sock")))
        };
        let mut router = Router::new();
        router
            .route(Method::Put, "/a", Access::Local, "Puts.", echo)
            .route(Method::Delete, "/a", Access::Local, "Removes.", nothing);
        let client = LocalClient::new(name.clone());
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let stopped = async move {
                let _ = stopped.await;
            };
            serve_local(&name, std::sync::Arc::new(router), stopped).await
        });
        let mut removed = client.delete_json::<()>("/a").await;
        for _ in 0..100 {
            if removed.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            removed = client.delete_json("/a").await;
        }
        removed.unwrap();
        assert_eq!(client.put_json::<_, u8>("/a", &7).await.unwrap(), 7);
        stop.send(()).unwrap();
        server.await.unwrap().unwrap();
    }
}
