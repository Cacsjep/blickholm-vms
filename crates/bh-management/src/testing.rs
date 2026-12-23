//! What the tests of this crate share beside `bh_node::testing`: refusals, health, a management
//! server with a database, and a browser. `tests/postgres.rs` takes this file in too.

// Neither of the two uses everything.
#![allow(dead_code)]

use std::net::Ipv4Addr;
use std::ops::Deref;
use std::time::Duration;

use bh_config::Settings;
use bh_http::{ClientError, Response};
use bh_model::error::ApiError;
use bh_model::service::ServiceKind;
use bh_node::testing::Running as Served;
use bh_node::{Ending, Node, PartState, Service};
use bh_tls::{Connector, Trust};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::sleep;

pub(crate) use bh_node::testing::{Folder, open, soon};

/// The settings of a database at a port where nothing listens.
pub(crate) fn unreachable() -> bh_config::Database {
    let holder = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    bh_config::Database {
        host: "127.0.0.1".to_owned(),
        port: holder.local_addr().unwrap().port(),
        name: "vms".to_owned(),
        user: "vms".to_owned(),
        password: "only-for-this-test".to_owned(),
    }
}

pub(crate) fn code_of(refusal: &Response) -> String {
    let error: ApiError = serde_json::from_slice(refusal.body()).unwrap();
    error.code
}

/// The status and the error of a call that was refused.
pub(crate) fn refused<T>(outcome: Result<T, ClientError>) -> (u16, ApiError) {
    match outcome {
        Err(ClientError::Refused { status, error }) => (status, error),
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("the call was not refused"),
    }
}

pub(crate) fn part(node: &Node, name: &str) -> Option<PartState> {
    let parts = node.health().parts();
    parts
        .into_iter()
        .find(|part| part.name == name)
        .map(|part| part.state)
}

pub(crate) async fn until(mut done: impl FnMut() -> bool) {
    soon(async {
        while !done() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

/// A management server that runs with the features it is given.
pub(crate) struct Running(Served);

impl Deref for Running {
    type Target = Served;

    fn deref(&self) -> &Served {
        &self.0
    }
}

impl Running {
    pub(crate) async fn start(
        database: Option<bh_config::Database>,
        features: impl FnOnce(&Node) -> Service,
    ) -> Self {
        let folder = Folder::new();
        let mut settings = Settings::defaults(ServiceKind::Management);
        settings.database = database;
        bh_config::save(&folder.places().settings_file, &settings).unwrap();
        Self(Served::start_in(folder, features).await)
    }

    pub(crate) async fn end(self) {
        self.0.node.stop().request();
        assert_eq!(self.0.end().await.unwrap(), Ending::Stopped);
    }
}

/// Speaks to the network channel as a browser does: it keeps the session cookie and sends it.
pub(crate) struct Browser {
    connector: Connector,
    address: String,
    /// The value of the session cookie.
    pub(crate) cookie: Option<String>,
    /// The access key, for one who is a program and no browser.
    pub(crate) key: Option<String>,
}

pub(crate) struct Answer {
    pub(crate) status: u16,
    head: String,
    body: Vec<u8>,
}

impl Browser {
    pub(crate) fn new(running: &Running) -> Self {
        Self {
            // It has to show some certificate; nothing here depends on which one.
            connector: Connector::new(&running.node.identity()).unwrap(),
            address: running.address.clone(),
            cookie: None,
            key: None,
        }
    }

    pub(crate) async fn call(&mut self, method: &str, path: &str, body: Option<&Value>) -> Answer {
        let body = body.map(Value::to_string).unwrap_or_default();
        let cookie = match &self.cookie {
            Some(value) => format!("cookie: bh_session={value}\r\n"),
            None => String::new(),
        };
        let key = match &self.key {
            Some(key) => format!("authorization: Bearer {key}\r\n"),
            None => String::new(),
        };
        let request = format!(
            "{method} {path} HTTP/1.1\r\nhost: {}\r\nconnection: close\r\n\
             content-type: application/json\r\ncontent-length: {}\r\n{cookie}{key}\r\n{body}",
            self.address,
            body.len()
        );
        let answer = Answer::read(&soon(self.exchange(&request)).await);
        if let Some(set) = answer.header("set-cookie") {
            let pair = set.split(';').next().unwrap();
            let value = pair.strip_prefix("bh_session=").unwrap();
            self.cookie = (!value.is_empty()).then(|| value.to_owned());
        }
        answer
    }

    /// Asks for a WebSocket and gives back all that comes until the server closes it. The texts
    /// can be read in it, because a server sends them as they are.
    pub(crate) async fn watch(&self, path: &str) -> String {
        let cookie = self.cookie.as_deref().unwrap_or_default();
        let request = format!(
            "GET {path} HTTP/1.1\r\nhost: {}\r\nconnection: Upgrade\r\nupgrade: websocket\r\n\
             sec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             cookie: bh_session={cookie}\r\n\r\n",
            self.address
        );
        String::from_utf8_lossy(&soon(self.exchange(&request)).await).into_owned()
    }

    async fn exchange(&self, request: &str) -> Vec<u8> {
        let tcp = TcpStream::connect(&self.address).await.unwrap();
        let connected = self.connector.connect(tcp, &Trust::FirstContact).await;
        let (mut stream, _) = connected.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();
        let mut received = Vec::new();
        // How the server closes the connection does not matter; what came before is kept.
        let _ = stream.read_to_end(&mut received).await;
        received
    }
}

impl Answer {
    fn read(received: &[u8]) -> Self {
        let end = received
            .windows(4)
            .position(|bytes| bytes == b"\r\n\r\n")
            .expect("an answer with a head");
        let head = String::from_utf8(received[..end].to_vec()).unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        Self {
            status,
            head,
            body: received[end + 4..].to_vec(),
        }
    }

    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.head
            .lines()
            .filter_map(|line| line.split_once(": "))
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    }

    pub(crate) fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// The status and the code of a refusal.
    pub(crate) fn refusal(&self) -> (u16, String) {
        (self.status, self.json::<ApiError>().code)
    }
}
