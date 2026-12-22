//! The two clients: one over HTTPS to another server, one over the local channel.

use std::fmt;
use std::time::Duration;

use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_tls::{Connector, TlsError, TlsStream, Trust};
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

/// Finding the address, connecting and the TLS handshake together.
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
const CALL_LIMIT: Duration = Duration::from_secs(30);

/// Why a call brought no value. `to` is the address or the local channel that was called.
#[derive(Debug)]
pub enum ClientError {
    /// No connection came about.
    Unreachable {
        /// Who was called.
        to: String,
        /// What the system said.
        reason: String,
    },
    /// The other side has another certificate than expected, or no secure connection came about.
    Tls {
        /// Who was called.
        to: String,
        /// What was wrong.
        error: Box<TlsError>,
    },
    /// A time limit passed.
    TimedOut {
        /// Who was called.
        to: String,
    },
    /// The connection broke, or what came back is not HTTP.
    Broken {
        /// Who was called.
        to: String,
        /// What went wrong.
        reason: String,
    },
    /// The other side answered with a status outside 200 to 299.
    Refused {
        /// The HTTP status.
        status: u16,
        /// The sentence the other side gave.
        sentence: String,
    },
    /// The answer is larger than [`crate::MAX_BODY`].
    TooLarge {
        /// Who was called.
        to: String,
    },
    /// The answer is not the JSON that was expected.
    BadAnswer {
        /// Who was called.
        to: String,
        /// What does not fit.
        reason: String,
    },
    /// The request could not be made from what the calling program gave.
    BadRequest {
        /// What is wrong with it.
        reason: String,
    },
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { to, reason } => write!(
                f,
                "No connection to {to} ({reason}): check the address and that the service runs \
                 there."
            ),
            Self::Tls { to, error } => write!(
                f,
                "No secure connection to {to}: check that it is the right server and compare \
                 its certificate ({error})."
            ),
            Self::TimedOut { to } => write!(
                f,
                "{to} did not answer in time: check that the service runs there and try again."
            ),
            Self::Broken { to, reason } => write!(
                f,
                "The connection to {to} broke before the answer was complete ({reason}): try \
                 again."
            ),
            Self::Refused { status, sentence } => {
                write!(
                    f,
                    "The request was refused with status {status}: {sentence}"
                )
            }
            Self::TooLarge { to } => write!(
                f,
                "The answer of {to} is larger than 1 MiB: check that it is a Blickholm service."
            ),
            Self::BadAnswer { to, reason } => write!(
                f,
                "The answer of {to} was not understood ({reason}): check that it is a Blickholm \
                 service of the same version."
            ),
            Self::BadRequest { reason } => write!(
                f,
                "The request could not be sent ({reason}): this is a mistake in the program, \
                 please report it."
            ),
        }
    }
}

impl std::error::Error for ClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Tls { error, .. } => Some(error.as_ref()),
            _ => None,
        }
    }
}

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
        within(CALL_LIMIT, to, async {
            let (stream, shown) = within(CONNECT_LIMIT, to, self.connect(to, trust)).await?;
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

    async fn call(&self, call: Call<'_>) -> Result<Bytes, ClientError> {
        let to = call.to;
        within(CALL_LIMIT, to, async {
            let connecting = async {
                system::connect(self.name.path())
                    .await
                    .map_err(|error| unreachable(to, &error))
            };
            let stream = within(CONNECT_LIMIT, to, connecting).await?;
            exchange(stream, call).await
        })
        .await
    }
}

/// One request, whatever carries it.
struct Call<'a> {
    /// Who is called, as an error names it.
    to: &'a str,
    /// The `Host` header.
    host: &'a str,
    path: &'a str,
    /// JSON to post; without it the call is a GET.
    body: Option<Vec<u8>>,
}

impl<'a> Call<'a> {
    fn get(to: &'a str, host: &'a str, path: &'a str) -> Self {
        Self {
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
            .uri(self.path)
            .header(HOST, self.host)
            .header(ACCEPT, "application/json");
        let request = match self.body {
            Some(json) => request
                .method(hyper::Method::POST)
                .header(CONTENT_TYPE, "application/json")
                .body(Full::new(Bytes::from(json))),
            None => request.body(Full::default()),
        };
        request.map_err(|error| ClientError::BadRequest {
            reason: error.to_string(),
        })
    }
}

async fn within<T>(
    limit: Duration,
    to: &str,
    work: impl Future<Output = Result<T, ClientError>>,
) -> Result<T, ClientError> {
    match timeout(limit, work).await {
        Ok(done) => done,
        Err(_) => Err(ClientError::TimedOut { to: to.to_owned() }),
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
        reason: error.to_string(),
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
    let sentence = match serde_json::from_slice::<ApiError>(&body) {
        // The other side chooses the length, and the sentence goes to a screen and a log.
        Ok(refusal) => refusal.error.chars().take(1000).collect(),
        Err(_) => "it gave no reason.".to_owned(),
    };
    Err(ClientError::Refused { status, sentence })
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
}
