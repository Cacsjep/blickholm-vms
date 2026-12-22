//! What the tests of this crate share: a node in a temporary folder, and a management server that
//! serves on channels of its own. `tests/postgres.rs` takes this file in too.

// Neither of the two uses everything.
#![allow(dead_code)]

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use bh_config::{Places, Settings};
use bh_http::{ClientError, LocalClient, LocalName, Response};
use bh_model::error::ApiError;
use bh_model::service::{ServiceInfo, ServiceKind};
use bh_node::{Ending, Node, PartState, Program, Service, serve};
use bh_service::Stop;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

/// A folder of one test, removed when the test ends, also when it fails.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new() -> Self {
        let path = std::env::temp_dir().join(unique());
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn places(&self) -> Places {
        Places {
            settings_file: self.0.join("settings.json"),
            certificate_folder: self.0.join("certificate"),
            log_folder: self.0.join("log"),
            data_folder: self.0.join("data"),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        "bh-management-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn local_name() -> LocalName {
    if cfg!(windows) {
        LocalName::at(format!(r"\\.\pipe\{}", unique()))
    } else {
        LocalName::at(std::env::temp_dir().join(format!("{}.sock", unique())))
    }
}

pub(crate) fn open(kind: ServiceKind, folder: &Folder) -> Node {
    let program = Program {
        kind,
        version: "1.2.3",
    };
    Node::open(program, folder.places(), Stop::new()).unwrap()
}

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

/// No test waits for ever.
pub(crate) async fn soon<T>(work: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(20), work)
        .await
        .expect("it took too long")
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
pub(crate) struct Running {
    pub(crate) node: Node,
    pub(crate) client: LocalClient,
    /// `host:port` of the network channel.
    pub(crate) address: String,
    task: JoinHandle<Result<Ending, ApiError>>,
    _folder: Folder,
}

impl Running {
    pub(crate) async fn start(
        database: Option<bh_config::Database>,
        features: impl FnOnce(&Node) -> Service,
    ) -> Self {
        let folder = Folder::new();
        let kind = ServiceKind::Management;
        let mut settings = Settings::defaults(kind);
        settings.database = database;
        bh_config::save(&folder.places().settings_file, &settings).unwrap();
        let node = open(kind, &folder);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (local, service) = (local_name(), features(&node));
        let task = {
            let (node, local) = (node.clone(), local.clone());
            tokio::spawn(async move { serve(&node, service, listener, &local).await })
        };
        let client = LocalClient::new(local);
        soon(async {
            while client.get_json::<ServiceInfo>("/api/info").await.is_err() {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        Self {
            node,
            client,
            address,
            task,
            _folder: folder,
        }
    }

    pub(crate) async fn end(self) {
        self.node.stop().request();
        let ending = soon(self.task).await.unwrap().unwrap();
        assert_eq!(ending, Ending::Stopped);
    }
}
