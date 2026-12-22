//! For tests only: a node in a temporary folder, and a management server that serves. The tests
//! of this crate and of the services use it; no program does.

// The exception for tests in clippy.toml does not reach a module that is always built.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use bh_config::Places;
use bh_http::{LocalClient, LocalName};
use bh_model::error::ApiError;
use bh_model::service::{ServiceInfo, ServiceKind};
use bh_service::Stop;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use crate::{Ending, Node, Program, Service, serve};

/// A folder of one test, removed when the test ends, also when it fails.
pub struct Folder(pub PathBuf);

impl Default for Folder {
    fn default() -> Self {
        Self::new()
    }
}

impl Folder {
    /// An empty folder of its own.
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(unique());
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// The places of a service that lives in this folder.
    pub fn places(&self) -> Places {
        Places {
            settings_file: self.0.join("settings.json"),
            certificate_folder: self.0.join("certificate"),
            log_folder: self.0.join("log"),
            data_folder: self.0.join("data"),
            web_folder: self.0.join("web"),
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
        "bh-node-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A local channel that no other test uses.
pub fn local_name() -> LocalName {
    if cfg!(windows) {
        LocalName::at(format!(r"\\.\pipe\{}", unique()))
    } else {
        LocalName::at(std::env::temp_dir().join(format!("{}.sock", unique())))
    }
}

/// A program of this kind with the version `1.2.3`.
pub fn program(kind: ServiceKind) -> Program {
    Program {
        kind,
        version: "1.2.3",
    }
}

/// The node of a service that lives in this folder.
pub fn open(kind: ServiceKind, folder: &Folder) -> Node {
    Node::open(program(kind), folder.places(), Stop::new()).unwrap()
}

/// A node with a folder of its own.
pub fn node(kind: ServiceKind) -> (Node, Folder) {
    let folder = Folder::new();
    (open(kind, &folder), folder)
}

/// No test waits for ever.
pub async fn soon<T>(work: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(20), work)
        .await
        .expect("it took too long")
}

/// A management server that serves on channels of its own.
pub struct Running {
    /// The node that serves.
    pub node: Node,
    /// A client of its local channel.
    pub client: LocalClient,
    /// The name of its local channel.
    pub local: LocalName,
    /// `host:port` of the network channel.
    pub address: String,
    /// Where it lives.
    pub folder: Folder,
    task: JoinHandle<Result<Ending, ApiError>>,
}

impl Running {
    /// Starts with the features it is given and returns when it answers.
    pub async fn start(features: impl FnOnce(&Node) -> Service) -> Self {
        Self::start_in(Folder::new(), features).await
    }

    /// Like [`Running::start`], in a folder that may already hold settings.
    pub async fn start_in(folder: Folder, features: impl FnOnce(&Node) -> Service) -> Self {
        let node = open(ServiceKind::Management, &folder);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (local, service) = (local_name(), features(&node));
        let task = {
            let (node, local) = (node.clone(), local.clone());
            tokio::spawn(async move { serve(&node, service, listener, &local).await })
        };
        let client = LocalClient::new(local.clone());
        for _ in 0..100 {
            if client.get_json::<ServiceInfo>("/api/info").await.is_ok() {
                return Self {
                    node,
                    client,
                    local,
                    address,
                    folder,
                    task,
                };
            }
            sleep(Duration::from_millis(20)).await;
        }
        panic!("the service did not start");
    }

    /// Waits until the service has ended; it does not ask it to.
    pub async fn end(self) -> Result<Ending, ApiError> {
        soon(self.task).await.unwrap()
    }
}
