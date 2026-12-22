//! What the tests share: values, a management server that answers as it is told, and a recording
//! server whose link is kept alive.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bh_config::{Management, Places};
use bh_http::{
    Access, ClientError, LocalClient, LocalName, Method, Request, Response, Router, serve_https,
};
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::{ServerId, SiteId};
use bh_model::name::DisplayName;
use bh_model::registration::{RegistrationRequest, RegistrationState};
use bh_model::server::Server;
use bh_model::service::{HostName, RecordingRole, ServiceInfo, ServiceKind};
use bh_node::{Node, PartState, Program};
use bh_service::Stop;
use bh_tls::{Acceptor, Identity, TlsError, load_or_create};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use super::{LinkState, LinkView, Pauses, Shared, Target, problem, work};

pub(super) fn fingerprint(pair: &str) -> Fingerprint {
    Fingerprint::parse(&pair.repeat(32)).unwrap()
}

pub(super) fn target() -> Target {
    Target {
        address: "192.0.2.10:7443".to_owned(),
        fingerprint: fingerprint("ab"),
    }
}

pub(super) fn registration(state: RegistrationState) -> Server {
    let site = SiteId::parse("7c9e6679-7425-40de-944b-e07fc1f90ae7").unwrap();
    Server {
        id: ServerId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap(),
        name: DisplayName::parse("Hall 1").unwrap(),
        host_name: HostName::parse("rec.vms.example").unwrap(),
        role: RecordingRole::Active,
        address: "192.0.2.20:7444".to_owned(),
        version: "1.2.3".to_owned(),
        fingerprint: fingerprint("ef"),
        state,
        site: (state == RegistrationState::Accepted).then_some(site),
    }
}

pub(super) fn unreachable() -> ClientError {
    ClientError::Unreachable {
        to: target().address,
        reason: "refused by the test".to_owned(),
    }
}

pub(super) fn other_certificate() -> ClientError {
    ClientError::Tls {
        to: target().address,
        error: Box::new(TlsError::OtherCertificate {
            expected: fingerprint("ab"),
            shown: fingerprint("cd"),
        }),
    }
}

/// Pauses a test can wait for.
pub(super) fn fast() -> Pauses {
    let short = Duration::from_millis(20);
    Pauses {
        pending: short,
        settled: short,
        retry_first: short,
        retry_most: short,
    }
}

/// No test waits for ever.
pub(super) async fn soon<T>(work: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(20), work)
        .await
        .expect("it took too long")
}

fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        "bh-recording-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A folder of one test, removed when the test ends, also when it fails.
pub(super) struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(unique());
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn identity(&self, name: &str) -> Identity {
        let folder = self.0.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        load_or_create(&folder, &["localhost".to_owned()]).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the fake makes of a registration.
type Answer = Result<RegistrationState, ApiError>;

/// A server with the two routes a recording server asks a management server for.
pub(super) struct Fake {
    pub(super) address: String,
    /// Of the certificate it started with.
    pub(super) fingerprint: Fingerprint,
    acceptor: Acceptor,
    answer: Arc<Mutex<Answer>>,
    seen: Arc<Mutex<Vec<RegistrationRequest>>>,
    stop: Stop,
    task: JoinHandle<()>,
    folder: Folder,
}

impl Fake {
    /// It says it is of this kind, and has every registration wait.
    pub(super) async fn start(kind: ServiceKind) -> Self {
        let folder = Folder::new();
        let identity = folder.identity("first");
        let acceptor = Acceptor::new(&identity).unwrap();
        let answer = Arc::new(Mutex::new(Ok(RegistrationState::Pending)));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let router = Arc::new(routes(kind, Arc::clone(&answer), Arc::clone(&seen)));
        let stop = Stop::new();
        let stopped = stop.clone();
        let task = tokio::spawn(serve_https(
            listener,
            acceptor.clone(),
            router,
            async move { stopped.wait().await },
        ));
        Self {
            address,
            fingerprint: identity.fingerprint().clone(),
            acceptor,
            answer,
            seen,
            stop,
            task,
            folder,
        }
    }

    /// What it answers from now on; an error is sent with status 503.
    pub(super) fn answers(&self, answer: Answer) {
        *self.answer.lock().unwrap() = answer;
    }

    pub(super) fn last_request(&self) -> RegistrationRequest {
        self.seen.lock().unwrap().last().unwrap().clone()
    }

    /// Shows another certificate from now on, and returns its fingerprint.
    pub(super) fn change_certificate(&self) -> Fingerprint {
        let identity = self.folder.identity("second");
        self.acceptor.replace(&identity).unwrap();
        identity.fingerprint().clone()
    }

    pub(super) async fn end(self) {
        self.stop.request();
        soon(self.task).await.unwrap();
    }
}

fn routes(
    kind: ServiceKind,
    answer: Arc<Mutex<Answer>>,
    seen: Arc<Mutex<Vec<RegistrationRequest>>>,
) -> Router {
    let role = (kind == ServiceKind::Recording).then_some(RecordingRole::Active);
    let name = HostName::parse("vms.example").unwrap();
    let info = ServiceInfo::new(kind, role, name, "1.2.3".to_owned()).unwrap();
    let mut router = Router::new();
    router
        .route(
            Method::Get,
            "/api/info",
            Access::Open,
            "Info.",
            move |_: Request| {
                let answer = Response::json(&info);
                async move { answer }
            },
        )
        .route(
            Method::Post,
            "/api/registrations",
            Access::Peer,
            "Registers.",
            move |request: Request| {
                let answer = register(&request, &answer, &seen);
                async move { answer }
            },
        );
    router
}

fn register(
    request: &Request,
    answer: &Mutex<Answer>,
    seen: &Mutex<Vec<RegistrationRequest>>,
) -> Result<Response, Response> {
    let asked: RegistrationRequest = request.json()?;
    let state = answer
        .lock()
        .unwrap()
        .clone()
        .map_err(|problem| Response::from_error(503, problem))?;
    let registration = Server {
        name: DisplayName::of_host(asked.name()),
        host_name: asked.name().clone(),
        role: asked.role(),
        address: asked.address().to_owned(),
        version: asked.version().to_owned(),
        fingerprint: request.caller().fingerprint().unwrap().clone(),
        ..registration(state)
    };
    seen.lock().unwrap().push(asked);
    Ok(Response::created(&registration))
}

fn node() -> (Node, Folder) {
    let folder = Folder::new();
    let places = Places {
        settings_file: folder.0.join("settings.json"),
        certificate_folder: folder.0.join("certificate"),
        log_folder: folder.0.join("log"),
        data_folder: folder.0.join("data"),
        web_folder: folder.0.join("web"),
    };
    let program = Program {
        kind: ServiceKind::Recording,
        version: "1.2.3",
    };
    (Node::open(program, places, Stop::new()).unwrap(), folder)
}

pub(super) fn shared() -> (Shared, Folder) {
    let (node, folder) = node();
    (Shared::new(&node), folder)
}

/// A recording server without channels, whose link is kept alive.
pub(super) struct Linked {
    pub(super) shared: Shared,
    pub(super) task: JoinHandle<()>,
    _folder: Folder,
}

impl Linked {
    /// It has no management server yet.
    pub(super) fn with(pauses: Pauses) -> Self {
        let (shared, folder) = shared();
        let task = tokio::spawn(work::keep(shared.clone(), pauses));
        Self {
            shared,
            task,
            _folder: folder,
        }
    }

    /// It remembers this management server and asks it often.
    pub(super) async fn to(fake: &Fake) -> Self {
        let linked = Self::with(fast());
        linked.remember(fake).await;
        linked.shared.follow_settings();
        linked
    }

    /// Only in the settings.
    pub(super) async fn remember(&self, fake: &Fake) {
        self.remember_at(&fake.address, &fake.fingerprint).await;
    }

    pub(super) async fn remember_at(&self, address: &str, fingerprint: &Fingerprint) {
        let management = Management {
            address: address.to_owned(),
            fingerprint: Some(fingerprint.clone()),
        };
        self.shared
            .node
            .change_settings(move |settings| settings.management = Some(management))
            .await
            .unwrap();
    }

    /// Waits for this state and returns the view of it.
    pub(super) async fn reaches(&self, state: LinkState) -> LinkView {
        let mut news = self.shared.link.subscribe();
        let reached = soon(news.wait_for(|link| link.state == state)).await;
        reached.unwrap().view()
    }

    /// Waits until the health part is like this.
    pub(super) async fn part_is(&self, fits: impl Fn(&PartState) -> bool) {
        let health = self.shared.node.health();
        soon(async {
            while !health
                .parts()
                .iter()
                .any(|part| part.name == problem::PART && fits(&part.state))
            {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    }

    pub(super) async fn part_has(&self, code: &str) {
        self.part_is(|state| match state {
            PartState::Ok => false,
            PartState::Working { what } => what.code == code,
            PartState::Failed { why } => why.code == code,
        })
        .await;
    }
}

/// The whole recording server on channels of its own.
pub(super) async fn serve_recording() -> (LocalClient, Node, Folder, JoinHandle<()>) {
    let (node, folder) = node();
    let local = if cfg!(windows) {
        LocalName::at(format!(r"\\.\pipe\{}", unique()))
    } else {
        LocalName::at(std::env::temp_dir().join(format!("{}.sock", unique())))
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let service = crate::features(&node);
    let client = LocalClient::new(local.clone());
    let task = {
        let node = node.clone();
        tokio::spawn(async move {
            bh_node::serve(&node, service, listener, &local)
                .await
                .unwrap();
        })
    };
    for _ in 0..100 {
        if client.get_json::<ServiceInfo>("/api/info").await.is_ok() {
            return (client, node, folder, task);
        }
        sleep(Duration::from_millis(20)).await;
    }
    panic!("the service did not start");
}
