//! The client for a service on the same computer.

use hyper::body::Bytes;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{CALL_LIMIT, CONNECT_LIMIT, Call, ClientError};
use super::{accepted, exchange, read_json, unreachable, within};
use crate::MAX_BODY;
use crate::local::{LocalName, system};
use crate::request::Method;

/// What a service answered, whatever its status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAnswer {
    /// The HTTP status.
    pub status: u16,
    /// The body as it came, JSON or empty.
    pub body: Vec<u8>,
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

    /// Passes a request on for someone who does not know its shapes: `body` is sent as it is, as
    /// JSON, and whatever the service answers is returned, a refusal too. Only a failure to get an
    /// answer is an error. `path` is like that of [`LocalClient::get_json`] and may carry a query.
    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<RawAnswer, ClientError> {
        let to = self.name.to_string();
        let mut call = Call::get(&to, "localhost", path);
        call.method = match method {
            Method::Get => hyper::Method::GET,
            Method::Post => hyper::Method::POST,
            Method::Put => hyper::Method::PUT,
            Method::Delete => hyper::Method::DELETE,
        };
        // The same upper end as for what is read.
        if body.is_some_and(|body| body.len() > MAX_BODY) {
            return Err(ClientError::BadRequest {
                reason: "the body is too large".to_owned(),
            });
        }
        call.body = body.map(<[u8]>::to_vec);
        let (status, body) = self.send(call).await?;
        Ok(RawAnswer {
            status,
            body: body.into(),
        })
    }

    /// The body of a good answer; any other answer is its refusal.
    async fn call(&self, call: Call<'_>) -> Result<Bytes, ClientError> {
        let (status, body) = self.send(call).await?;
        accepted(status, body)
    }

    async fn send(&self, call: Call<'_>) -> Result<(u16, Bytes), ClientError> {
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use bh_model::error::ApiError;

    use super::*;

    /// A channel of one test.
    fn channel(test: &str) -> LocalName {
        let file = format!("bh-http-client-{test}-{}", std::process::id());
        if cfg!(windows) {
            LocalName::at(format!(r"\\.\pipe\{file}"))
        } else {
            LocalName::at(std::env::temp_dir().join(format!("{file}.sock")))
        }
    }

    #[tokio::test]
    async fn a_put_and_a_delete_reach_their_routes() {
        use crate::{Access, Request, Response, Router, serve_local};

        async fn echo(request: Request) -> Result<Response, Response> {
            Ok(Response::json(&request.json::<u8>()?))
        }
        async fn nothing(_: Request) -> Response {
            Response::empty()
        }

        let name = channel("put-delete");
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
            serve_local(&name, Arc::new(router), stopped).await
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

    #[tokio::test]
    async fn a_request_passes_on_body_query_and_any_status() {
        use crate::{Access, Request, Response, Router, serve_local};

        async fn echo(request: Request) -> Result<Response, Response> {
            let number = request.json::<u8>()?;
            let extra = request.query("n").unwrap_or("").to_owned();
            Ok(Response::json(&format!("{number}{extra}")))
        }

        let name = channel("request");
        let mut router = Router::new();
        router.route(Method::Post, "/a", Access::Local, "Echoes.", echo);
        let client = LocalClient::new(name.clone());
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let stopped = async move {
                let _ = stopped.await;
            };
            serve_local(&name, Arc::new(router), stopped).await
        });
        let send = || client.request(Method::Post, "/a?n=x", Some(b"7"));
        let mut answer = send().await;
        for _ in 0..100 {
            if answer.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            answer = send().await;
        }
        let answer = answer.unwrap();
        assert_eq!(
            (answer.status, answer.body.as_slice()),
            (200, &br#""7x""#[..])
        );
        let missing = client.request(Method::Get, "/none", None).await.unwrap();
        assert_eq!(missing.status, 404);
        let refusal: ApiError = serde_json::from_slice(&missing.body).unwrap();
        assert!(!refusal.error.is_empty());
        stop.send(()).unwrap();
        server.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_service_that_is_not_there_is_an_error() {
        let client = LocalClient::new(channel("nobody"));
        let answer = client.request(Method::Get, "/a", None).await;
        assert!(matches!(answer, Err(ClientError::Unreachable { .. })));
    }
}
