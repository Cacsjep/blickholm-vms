//! Opening a WebSocket at another server.

use bh_model::fingerprint::Fingerprint;
use bh_tls::{TlsStream, Trust};
use hyper::StatusCode;
use hyper::client::conn::http1;
use ring::rand::{SecureRandom, SystemRandom};
use tokio::task::JoinSet;

use super::{CALL_LIMIT, CONNECT_LIMIT, Call, Client, ClientError};
use super::{accepted, broken, within};
use crate::adapter::{BodyError, Stream, read_body};
use crate::ws::{Io, Limits, WebSocket, handshake, open_client};

impl Client {
    /// Opens a WebSocket at another server and shows it this server's certificate. `addr`,
    /// `path`, `trust` and the fingerprint are like those of [`Client::get_json`]. A refusal of
    /// the other side is [`ClientError::Refused`], as for any call.
    pub async fn websocket(
        &self,
        addr: &str,
        path: &str,
        trust: &Trust,
        limits: Limits,
    ) -> Result<(WebSocket, Fingerprint), ClientError> {
        within(CALL_LIMIT, addr, true, async {
            let connecting = self.connect(addr, trust);
            let (stream, shown) = within(CONNECT_LIMIT, addr, false, connecting).await?;
            let io = upgrade(stream, Call::get(addr, addr, path)).await?;
            Ok((open_client(io, limits), shown))
        })
        .await
    }
}

/// Asks for the change of this connection and returns it changed.
async fn upgrade(stream: TlsStream, call: Call<'_>) -> Result<Io, ClientError> {
    let to = call.to;
    let bad_answer = |reason: &str| ClientError::BadAnswer {
        to: to.to_owned(),
        reason: reason.to_owned(),
    };
    let mut nonce = [0; 16];
    let random = SystemRandom::new().fill(&mut nonce);
    let mut request = call.into_http()?;
    let key = handshake::ask(request.headers_mut(), nonce)
        .filter(|_| random.is_ok())
        .ok_or_else(|| ClientError::BadRequest {
            reason: "the system gave no random numbers".to_owned(),
        })?;

    let (mut sender, connection) = http1::handshake(Stream::new(stream))
        .await
        .map_err(|error| broken(to, &error))?;
    // A set, because dropping it closes a connection that did not change. One that did has left
    // this task by then.
    let mut driver = JoinSet::new();
    driver.spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    let mut answer = sender
        .send_request(request)
        .await
        .map_err(|error| broken(to, &error))?;
    if answer.status() != StatusCode::SWITCHING_PROTOCOLS {
        let status = answer.status().as_u16();
        let body = match read_body(answer.body_mut()).await {
            Ok(body) => body,
            Err(BodyError::TooLarge) => return Err(ClientError::TooLarge { to: to.to_owned() }),
            Err(BodyError::Broken(error)) => return Err(broken(to, &error)),
        };
        accepted(status, body)?;
        return Err(bad_answer("it did not open a WebSocket"));
    }
    handshake::check(answer.headers(), &key).map_err(bad_answer)?;
    hyper::upgrade::on(&mut answer)
        .await
        .map(Io)
        .map_err(|error| broken(to, &error))
}
