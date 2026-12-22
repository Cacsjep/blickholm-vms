//! The handle every part of a service holds: who it is, its settings, its certificate, its stop
//! and how it is.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use bh_config::{ConfigError, Places, Settings};
use bh_http::{Client, Request};
use bh_model::error::{ApiError, ModelError};
use bh_model::fingerprint::Fingerprint;
use bh_model::service::{RecordingRole, ServiceInfo, ServiceKind};
use bh_service::Stop;
use bh_tls::{Acceptor, Connector, Identity, TlsError};

use crate::certificate;
use crate::clock;
use crate::health::Health;
use crate::host::host_name;
use crate::program::Program;
use crate::settings::{Change, needs_restart};

/// A service from the inside. Clones are the same node and cost nothing.
#[derive(Clone)]
pub struct Node {
    inner: Arc<Inner>,
}

struct Inner {
    program: Program,
    places: Places,
    info: RwLock<ServiceInfo>,
    settings: RwLock<Settings>,
    /// The port the service started with.
    port: u16,
    identity: RwLock<Identity>,
    /// Held while files are exchanged, so that two changes come one after the other. Readers of
    /// the settings do not wait for the disk.
    changing: Mutex<()>,
    acceptor: Acceptor,
    connector: Connector,
    client: Client,
    health: Health,
    stop: Stop,
    restart: AtomicBool,
    since: u64,
}

impl Node {
    /// Reads the settings and the certificate from `places` and makes a certificate when there is
    /// none. It reads files with blocking calls. [`crate::run`] calls it; it is public for tests,
    /// which give a temporary folder and `Stop::new()`.
    pub fn open(program: Program, places: Places, stop: Stop) -> Result<Self, ApiError> {
        let name = host_name().map_err(|problem| problem.api_error())?;
        let settings = bh_config::load(&places.settings_file, program.kind)
            .map_err(|problem| problem.api_error())?;
        // Another role can be given while the service runs, see `set_role`.
        let role = match program.kind {
            ServiceKind::Management => None,
            ServiceKind::Recording => Some(settings.role.unwrap_or(RecordingRole::Active)),
        };
        let mut names = vec![name.as_str().to_owned()];
        if name.as_str() != "localhost" {
            names.push("localhost".to_owned());
        }
        let info = ServiceInfo::new(program.kind, role, name, program.version.to_owned())
            .map_err(|problem| problem.api_error())?;
        let failed = |problem: TlsError| certificate::tls_error(&problem);
        let identity =
            bh_tls::load_or_create(&places.certificate_folder, &names).map_err(failed)?;
        let acceptor = Acceptor::new(&identity).map_err(failed)?;
        let connector = Connector::new(&identity).map_err(failed)?;
        let node = Self {
            inner: Arc::new(Inner {
                program,
                places,
                info: RwLock::new(info),
                port: settings.port,
                settings: RwLock::new(settings),
                identity: RwLock::new(identity),
                changing: Mutex::new(()),
                acceptor,
                client: Client::new(connector.clone()),
                connector,
                health: Health::default(),
                stop,
                restart: AtomicBool::new(false),
                since: clock::now(),
            }),
        };
        node.check_certificate();
        Ok(node)
    }

    pub fn kind(&self) -> ServiceKind {
        self.inner.program.kind
    }

    pub fn version(&self) -> &'static str {
        self.inner.program.version
    }

    pub fn places(&self) -> &Places {
        &self.inner.places
    }

    /// What the service says about itself to other servers.
    pub fn info(&self) -> ServiceInfo {
        get(&self.inner.info)
    }

    /// The role of a recording server, which is that of its settings, or active, until this is
    /// called. A management server has none, so it is an error there.
    pub fn set_role(&self, role: RecordingRole) -> Result<(), ModelError> {
        let old = self.info();
        let info = ServiceInfo::new(
            old.kind(),
            Some(role),
            old.name().clone(),
            old.version().to_owned(),
        )?;
        set(&self.inner.info, info);
        Ok(())
    }

    /// The settings as they are now.
    pub fn settings(&self) -> Settings {
        get(&self.inner.settings)
    }

    /// The port the service took at its start, which is not that of the settings after a change.
    /// The health part `listener` says when it could not be opened.
    pub fn port(&self) -> u16 {
        self.inner.port
    }

    /// Whether the settings hold something that only counts after a restart.
    pub fn restart_needed(&self) -> bool {
        needs_restart(self.port(), &self.settings())
    }

    /// Changes the settings: `change` gets the current ones, the result is checked and written to
    /// the file, and only then it counts. On an error nothing has changed. A handler answers one
    /// with [`crate::settings_refused`]. A change that has begun is finished also when the caller
    /// goes away.
    pub async fn change_settings(
        &self,
        change: impl FnOnce(&mut Settings) + Send + 'static,
    ) -> Result<Change, ConfigError> {
        let node = self.clone();
        match tokio::task::spawn_blocking(move || node.change_now(change)).await {
            Ok(changed) => changed,
            Err(ended) => Err(ConfigError::Write {
                path: self.places().settings_file.clone(),
                source: io::Error::other(ended),
            }),
        }
    }

    fn change_now(&self, change: impl FnOnce(&mut Settings)) -> Result<Change, ConfigError> {
        let _one_at_a_time = self.changing();
        let before = self.settings();
        let mut settings = before.clone();
        change(&mut settings);
        // `save` checks too, but blames the file for a value that somebody has just typed.
        settings.check(self.kind())?;
        if settings != before {
            bh_config::save(&self.places().settings_file, &settings)?;
            set(&self.inner.settings, settings.clone());
            bh_log::info!("The settings were changed.");
        }
        Ok(Change {
            restart_needed: needs_restart(self.port(), &settings),
            settings,
        })
    }

    /// The certificate this service shows now.
    pub fn identity(&self) -> Identity {
        get(&self.inner.identity)
    }

    pub fn fingerprint(&self) -> Fingerprint {
        self.identity().fingerprint().clone()
    }

    /// Puts another certificate in use, in the files and for every connection made from now on.
    /// `replace` gets the folder of the certificate. It blocks.
    pub(crate) fn exchange_certificate(
        &self,
        replace: impl FnOnce(&Path) -> Result<Identity, TlsError>,
    ) -> Result<Identity, TlsError> {
        let _one_at_a_time = self.changing();
        let identity = replace(&self.places().certificate_folder)?;
        self.inner.acceptor.replace(&identity)?;
        self.inner.connector.replace(&identity)?;
        set(&self.inner.identity, identity.clone());
        self.check_certificate();
        Ok(identity)
    }

    /// Sets the health part `certificate`. A certificate runs out without anybody touching it, so
    /// this is done again whenever somebody asks for the status.
    pub(crate) fn check_certificate(&self) {
        match certificate::validity(self.identity().info(), clock::now()) {
            Ok(()) => self.health().ok("certificate"),
            Err(problem) => self
                .health()
                .failed("certificate", certificate::tls_error(&problem)),
        }
    }

    pub(crate) fn acceptor(&self) -> &Acceptor {
        &self.inner.acceptor
    }

    /// Calls other servers and shows them the certificate of this one, also after an exchange.
    pub fn client(&self) -> &Client {
        &self.inner.client
    }

    /// Completes when the service has to end.
    pub fn stop(&self) -> &Stop {
        &self.inner.stop
    }

    /// Where every part of the service says how it is.
    pub fn health(&self) -> &Health {
        &self.inner.health
    }

    /// Ends the service in good order, with every answer sent, and has it started again.
    pub fn restart(&self) {
        // Before the stop: whoever wakes from it reads this.
        self.inner.restart.store(true, Ordering::SeqCst);
        self.stop().request();
    }

    pub(crate) fn restart_requested(&self) -> bool {
        self.inner.restart.load(Ordering::SeqCst)
    }

    /// When the service started, in seconds since 1970.
    pub fn running_since(&self) -> u64 {
        self.inner.since
    }

    /// Makes a route handler of an `async fn(Node, Request)`.
    pub fn handler<H, Fut>(
        &self,
        handler: H,
    ) -> impl Fn(Request) -> Fut + Send + Sync + 'static + use<H, Fut>
    where
        H: Fn(Node, Request) -> Fut + Send + Sync + 'static,
        Fut: Future + Send + 'static,
    {
        let node = self.clone();
        move |request| handler(node.clone(), request)
    }

    fn changing(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner
            .changing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The locks are held only to copy or put a whole value, so a poisoned one holds a good value.
fn get<T: Clone>(lock: &RwLock<T>) -> T {
    lock.read().unwrap_or_else(PoisonError::into_inner).clone()
}

fn set<T>(lock: &RwLock<T>, value: T) {
    *lock.write().unwrap_or_else(PoisonError::into_inner) = value;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, node, program};

    #[test]
    fn a_new_node_has_defaults_and_a_certificate_that_stays() {
        let (first, folder) = node(ServiceKind::Recording);
        assert_eq!(first.settings(), Settings::defaults(ServiceKind::Recording));
        assert_eq!(first.info().role(), Some(RecordingRole::Active));
        assert_eq!(first.info().version(), "1.2.3");
        let second = Node::open(
            program(ServiceKind::Recording),
            folder.places(),
            Stop::new(),
        )
        .unwrap();
        assert_eq!(first.fingerprint(), second.fingerprint());
    }

    #[test]
    fn a_broken_settings_file_is_named() {
        let folder = Folder::new();
        let places = folder.places();
        std::fs::write(&places.settings_file, "{").unwrap();
        let ended = Node::open(
            program(ServiceKind::Management),
            places.clone(),
            Stop::new(),
        );
        let problem = ended.err().unwrap();
        assert_eq!(problem.code, "settings.not_understood");
        let file = places.settings_file.display().to_string();
        assert!(problem.error.contains(&file), "{}", problem.error);
    }

    #[test]
    fn only_a_recording_server_takes_a_role() {
        let (recording, _one) = node(ServiceKind::Recording);
        recording.set_role(RecordingRole::Failover).unwrap();
        assert_eq!(recording.info().role(), Some(RecordingRole::Failover));
        let (management, _two) = node(ServiceKind::Management);
        assert!(management.set_role(RecordingRole::Active).is_err());
        assert_eq!(management.info().role(), None);
    }

    #[test]
    fn a_recording_server_starts_in_the_role_of_its_settings() {
        let folder = Folder::new();
        let places = folder.places();
        std::fs::write(&places.settings_file, r#"{"role":"failover"}"#).unwrap();
        let node = Node::open(program(ServiceKind::Recording), places, Stop::new()).unwrap();
        assert_eq!(node.info().role(), Some(RecordingRole::Failover));
    }

    #[tokio::test]
    async fn a_change_is_in_the_file_and_in_the_node() {
        let (node, folder) = node(ServiceKind::Management);
        let changed = node.change_settings(|s| s.port = 7500).await.unwrap();
        assert!(changed.restart_needed && node.restart_needed());
        assert_eq!(node.settings().port, 7500);
        assert_eq!(node.port(), 7443);
        let file = folder.places().settings_file;
        let stored = bh_config::load(&file, ServiceKind::Management).unwrap();
        assert_eq!(stored, node.settings());

        let back = node.change_settings(|s| s.port = 7443).await.unwrap();
        assert!(!back.restart_needed);
    }

    #[tokio::test]
    async fn a_wrong_change_changes_nothing() {
        let (node, folder) = node(ServiceKind::Management);
        let before = node.settings();
        let refused = node.change_settings(|s| s.port = 0).await;
        assert!(matches!(refused, Err(ConfigError::ZeroPort { .. })));
        assert_eq!(node.settings(), before);
        assert!(!folder.places().settings_file.exists());
    }
}
