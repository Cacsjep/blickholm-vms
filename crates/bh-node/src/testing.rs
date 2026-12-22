//! What the tests of this crate share: a node in a temporary folder, and one that serves.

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
pub(crate) struct Folder(pub(crate) PathBuf);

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
        "bh-node-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

pub(crate) fn local_name() -> LocalName {
    if cfg!(windows) {
        LocalName::at(format!(r"\\.\pipe\{}", unique()))
    } else {
        LocalName::at(std::env::temp_dir().join(format!("{}.sock", unique())))
    }
}

pub(crate) fn program(kind: ServiceKind) -> Program {
    Program {
        kind,
        version: "1.2.3",
    }
}

pub(crate) fn node(kind: ServiceKind) -> (Node, Folder) {
    let folder = Folder::new();
    let node = Node::open(program(kind), folder.places(), Stop::new()).unwrap();
    (node, folder)
}

/// No test waits for ever.
pub(crate) async fn soon<T>(work: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(20), work)
        .await
        .expect("it took too long")
}

/// A management server that serves on channels of its own.
pub(crate) struct Running {
    pub(crate) node: Node,
    pub(crate) client: LocalClient,
    pub(crate) local: LocalName,
    /// `host:port` of the network channel.
    pub(crate) address: String,
    pub(crate) folder: Folder,
    task: JoinHandle<Result<Ending, ApiError>>,
}

impl Running {
    pub(crate) async fn start(features: impl FnOnce(&Node) -> Service) -> Self {
        let (node, folder) = node(ServiceKind::Management);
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

    pub(crate) async fn end(self) -> Result<Ending, ApiError> {
        soon(self.task).await.unwrap()
    }
}
