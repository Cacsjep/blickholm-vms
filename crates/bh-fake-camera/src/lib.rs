//! The invented RTSP camera of the tests, on this computer and told how to behave: what it says is
//! here, how it sends in `serve`. For the tests of `bh-rtsp` and of the crates above it; the only
//! program that uses it is the simulated camera, `bh-sim-device`. It may use `bh-driver`,
//! `bh-model`, `bh-rtp`, `bh-rtsp-wire`, `bh-tls` and `tokio`.
#![allow(clippy::unwrap_used)]

mod serve;

use std::io;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bh_driver::{DigestSession, Login, offers};
use bh_model::fingerprint::Fingerprint;
use bh_rtp::base64;
use bh_rtp::testing::{H264_PPS, h264_sps};
use bh_tls::{Acceptor, Identity};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

use serve::{Line, Tunnels, serve};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    Works,
    Refused,
    /// The connection ends with it.
    Closes,
    /// It works, and soon after the camera ends the connection.
    ClosesLater,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sends {
    /// A key frame, four others, and so on.
    KeyFrames,
    /// A key frame only when it is asked for one.
    OnRequest,
    /// One key frame and then nothing.
    One,
    Nothing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Udp {
    Works,
    /// It is set up, but nothing arrives.
    Blocked,
    /// It only sends over TCP.
    Refused,
    /// Of two packets the second comes first.
    Swaps,
}

#[derive(Clone, Copy)]
pub struct Script {
    pub challenge: Option<&'static str>,
    pub public: &'static str,
    pub pause: Pause,
    pub sends: Sends,
    pub udp: Udp,
    /// Beside the video it has sound (G.711) and metadata.
    pub more_tracks: bool,
    pub timeout: u32,
    /// The paths it has a stream at. Empty: at every path.
    pub paths: &'static [&'static str],
    /// Answers in place of the usual ones: method and status line.
    pub refuses: Option<(&'static str, &'static str)>,
}

impl Script {
    pub const USUAL: Self = Self {
        challenge: None,
        public: "OPTIONS, DESCRIBE, SETUP, PLAY, PAUSE, TEARDOWN, GET_PARAMETER",
        pause: Pause::Works,
        sends: Sends::KeyFrames,
        udp: Udp::Works,
        more_tracks: false,
        timeout: 60,
        paths: &[],
        refuses: None,
    };
}

impl Default for Script {
    fn default() -> Self {
        Self::USUAL
    }
}

/// Pictures in place of the few bytes that only look like some. `Script::sends` does not matter
/// then.
pub trait Pictures: Send + Sync {
    /// SPS and PPS.
    fn sets(&self) -> [Vec<u8>; 2];

    /// The time from one picture to the next.
    fn every(&self) -> Duration;

    /// For one connection.
    fn begin(&self) -> Box<dyn Show>;
}

pub trait Show: Send {
    /// The next picture, one unit. After a start and when the client asked for one, `key_asked`
    /// is set and it has to be a key frame.
    fn next(&mut self, key_asked: bool) -> Vec<u8>;
}

/// What a camera has that is more than a test of its protocol needs.
pub struct Own {
    pub login: Login,
    pub pictures: Arc<dyn Pictures>,
}

/// What all connections of a camera share.
struct Model {
    script: Script,
    login: Login,
    pictures: Option<Arc<dyn Pictures>>,
    /// It speaks TLS only: with the first at the first connection and so on, then with the last.
    tls: Vec<Acceptor>,
    connections: AtomicUsize,
}

const MORE_TRACKS: &str = "m=audio 0 RTP/AVP 0\r\na=control:track=2\r\n\
    m=application 0 RTP/AVP 98\r\na=rtpmap:98 vnd.onvif.metadata/90000\r\na=control:track=3\r\n";

pub fn login() -> Login {
    Login {
        user: "vms".to_owned(),
        password: "hunter2".to_owned(),
    }
}

type Seen = Arc<Mutex<Vec<String>>>;
/// Far more than a test looks at.
const MAX_SEEN: usize = 10_000;

pub struct Camera {
    pub port: u16,
    certificate: Option<Fingerprint>,
    seen: Seen,
    task: JoinHandle<()>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Camera {
    pub async fn new(script: Script) -> Self {
        let model = Model {
            script,
            login: login(),
            pictures: None,
            tls: Vec::new(),
            connections: AtomicUsize::new(0),
        };
        Self::listen(0, model).await.unwrap()
    }

    /// The same inside TLS, with a certificate of its own. At its port it takes RTSP and the
    /// tunnel.
    pub async fn secure(script: Script) -> Self {
        Self::with(script, &[identity()]).await
    }

    /// The first connection reaches it, every other one somebody with another certificate.
    pub async fn exchanged(script: Script) -> Self {
        Self::with(script, &[identity(), identity()]).await
    }

    async fn with(script: Script, identities: &[Identity]) -> Self {
        let acceptors = identities.iter().map(|one| Acceptor::new(one).unwrap());
        let model = Model {
            script,
            login: login(),
            pictures: None,
            tls: acceptors.collect(),
            connections: AtomicUsize::new(0),
        };
        let mut camera = Self::listen(0, model).await.unwrap();
        camera.certificate = Some(identities[0].fingerprint().clone());
        camera
    }

    /// Of one that speaks TLS.
    pub fn certificate(&self) -> Option<&Fingerprint> {
        self.certificate.as_ref()
    }

    /// `port` 0 is any free one.
    pub async fn open(port: u16, script: Script, own: Own) -> io::Result<Self> {
        let model = Model {
            script,
            login: own.login,
            pictures: Some(own.pictures),
            tls: Vec::new(),
            connections: AtomicUsize::new(0),
        };
        Self::listen(port, model).await
    }

    async fn listen(port: u16, model: Model) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port)).await?;
        let port = listener.local_addr()?.port();
        let model = Arc::new(model);
        let seen = Seen::default();
        let log = Arc::clone(&seen);
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            let tunnels = Tunnels::default();
            while let Ok((stream, _)) = listener.accept().await {
                while connections.try_join_next().is_some() {}
                connections.spawn(take(
                    stream,
                    Arc::clone(&model),
                    Arc::clone(&log),
                    Arc::clone(&tunnels),
                ));
            }
        });
        Ok(Self {
            port,
            certificate: None,
            seen,
            task,
        })
    }

    /// The methods asked for, and `RR`, `PLI` or `HOLE` (an empty one) for a packet.
    pub fn methods(&self) -> Vec<String> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .map(|text| text.split(' ').next().unwrap().to_owned())
            .collect()
    }

    pub fn count(&self, method: &str) -> usize {
        self.methods().iter().filter(|name| *name == method).count()
    }
}

/// Makes the handshake, if there is one, and serves.
async fn take(
    stream: TcpStream,
    model: Arc<Model>,
    seen: Seen,
    tunnels: Tunnels,
) -> io::Result<()> {
    let number = model.connections.fetch_add(1, Ordering::Relaxed);
    let line: Line = match model.tls.get(number).or(model.tls.last()) {
        Some(acceptor) => {
            let accepted = acceptor.accept(stream).await;
            Box::new(
                accepted
                    .map_err(|error| io::Error::other(error.to_string()))?
                    .0,
            )
        }
        None => Box::new(stream),
    };
    serve(line, model, seen, tunnels).await
}

/// A new one. `bh-tls` makes it as files, so it needs a folder for a moment.
fn identity() -> Identity {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("bh-fake-camera-{}-{number}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let made = bh_tls::load_or_create(&folder, &["camera.example".to_owned()]);
    std::fs::remove_dir_all(&folder).unwrap();
    made.unwrap()
}

fn header<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
}

/// Digest without `qop` has no random part, so the right answer is always the same.
fn is_signed(model: &Model, challenge: &str, method: &str, text: &str) -> bool {
    let Some(given) = header(text, "Authorization") else {
        return false;
    };
    let expected = match offers([challenge]).digest.pop() {
        Some(digest) => {
            let uri = text.split(' ').nth(1).unwrap();
            DigestSession::new(digest)
                .unwrap()
                .sign(&model.login, method, uri)
        }
        None => {
            let both = format!("{}:{}", model.login.user, model.login.password);
            format!("Basic {}", base64::encode(both.as_bytes()))
        }
    };
    // Other clients put the parts of a digest in another order.
    let response = |text: &str| {
        Some(
            text.split_once("response=\"")?
                .1
                .split('"')
                .next()?
                .to_owned(),
        )
    };
    given == expected || response(given).is_some_and(|given| Some(given) == response(&expected))
}

/// `ports` are its own for UDP, when that was asked for and is to be used.
fn answer(model: &Model, method: &str, text: &str, ports: Option<(u16, u16)>) -> String {
    let script = &model.script;
    let cseq = header(text, "CSeq").unwrap();
    let with = |status: &str, more: &str| format!("RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n{more}");
    if let Some(challenge) = script.challenge
        && method != "OPTIONS"
        && !is_signed(model, challenge, method, text)
    {
        let more = format!("WWW-Authenticate: {challenge}\r\n\r\n");
        return with("401 Unauthorized", &more);
    }
    if let Some((_, status)) = script.refuses.filter(|(refused, _)| *refused == method) {
        return with(status, "\r\n");
    }
    let known = |path: &&str| {
        text.split(' ')
            .nth(1)
            .is_some_and(|url| url.ends_with(*path))
    };
    if method == "DESCRIBE" && !script.paths.is_empty() && !script.paths.iter().any(known) {
        return with("404 Not Found", "\r\n");
    }
    match method {
        "OPTIONS" => with("200 OK", &format!("Public: {}\r\n\r\n", script.public)),
        "DESCRIBE" => {
            let sets = match &model.pictures {
                Some(pictures) => pictures.sets(),
                None => [h264_sps(640, 360), H264_PPS.to_vec()],
            };
            let sets = sets.map(|set| base64::encode(&set));
            let more_tracks = if script.more_tracks { MORE_TRACKS } else { "" };
            let body = format!(
                "v=0\r\na=control:*\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
                 a=fmtp:96 sprop-parameter-sets={}\r\na=control:track=1\r\n{more_tracks}",
                sets.join(",")
            );
            let length = body.len();
            let more = format!("Content-Length: {length}\r\n\r\n{body}");
            with("200 OK", &more)
        }
        "SETUP" if script.udp == Udp::Refused && text.contains("client_port") => {
            with("461 Unsupported Transport", "\r\n")
        }
        "SETUP" => {
            let transport = match ports {
                Some((first, second)) => {
                    format!("Transport: RTP/AVP;unicast;server_port={first}-{second}")
                }
                None => "Transport: RTP/AVP/TCP;unicast;interleaved=0-1".to_owned(),
            };
            let more = format!(
                "{transport}\r\nSession: 42;timeout={}\r\n\r\n",
                script.timeout
            );
            with("200 OK", &more)
        }
        _ if header(text, "Session") != Some("42") => with("454 Session Not Found", "\r\n"),
        "PAUSE" if script.pause == Pause::Refused => with("405 Method Not Allowed", "\r\n"),
        _ => with("200 OK", "\r\n"),
    }
}
