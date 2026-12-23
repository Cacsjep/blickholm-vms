//! What a caller holds: a camera that was signed in to and described, then one of its streams,
//! ready or running.

mod actor;
mod alive;
mod delivery;
mod link;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use bh_driver::{DriverError, Fault, SignIn, Sink, StartWay, Step};
use bh_media::StreamConfig;
use bh_model::fingerprint::Fingerprint;
use bh_rtp::sdp::{self, Track, TrackKind};
use bh_rtsp_wire::url::{given, resolve};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::connection::{Connection, Question};
use crate::target::Target;
use crate::transport::{InUse, Transport};
use actor::{Actor, Command, Reply};
use delivery::{Delivery, assembler};
use link::{Link, Trouble};

/// A camera that told us its streams, over a connection that is open.
pub struct Described {
    connection: Connection,
    target: Arc<Target>,
    /// The address the others are relative to, and the one for all tracks together.
    base: String,
    aggregate: String,
    /// The requests the camera says it knows. Empty when it does not say.
    known: Vec<String>,
    tracks: Vec<Track>,
}

/// Connects, signs in when the camera asks for it, and reads which streams there are. Over every
/// open transport: an encrypted one needs a word about the certificate.
pub async fn connect(target: Target) -> Result<Described, DriverError> {
    if target.transport.is_encrypted() {
        return Err(mixed_up(&target, "encrypted RTSP without `connect_secure`"));
    }
    open(target, None).await
}

/// The same inside TLS, over `Transport::Secure` or `Transport::Https`. `remembered` is the
/// certificate this camera is known by; another one is refused before anything is sent. `None` is
/// for the first contact only: any certificate is taken, and the caller remembers
/// [`Described::certificate`].
pub async fn connect_secure(
    target: Target,
    remembered: Option<&Fingerprint>,
) -> Result<Described, DriverError> {
    if !target.transport.is_encrypted() {
        return Err(mixed_up(&target, "`connect_secure` over an open transport"));
    }
    open(target, remembered).await
}

/// A mistake of ours, not of the camera.
pub(crate) fn mixed_up(target: &Target, what: &str) -> DriverError {
    let fault = Fault::Internal {
        r#where: what.to_owned(),
    };
    target.error(fault, Step::Find)
}

async fn open(target: Target, remembered: Option<&Fingerprint>) -> Result<Described, DriverError> {
    let target = Arc::new(target);
    let connection = Connection::open(&target, remembered).await;
    let connection = connection.map_err(|fault| target.error(fault, Step::Find))?;
    let described = describe(connection, &target).await;
    described.map_err(|fault| target.error(fault, Step::ReadStreams))
}

async fn describe(mut connection: Connection, target: &Arc<Target>) -> Result<Described, Fault> {
    let url = target.url.to_string();
    let options = Question {
        method: "OPTIONS",
        uri: &url,
        headers: &[],
    };
    let options = connection.ask(&options, &mut |_, _| {}).await?;
    // A camera that refuses even this question may still answer the next.
    let known = options
        .all("Public")
        .filter(|_| options.is_success())
        .flat_map(|list| list.split(','))
        .map(|method| method.trim().to_ascii_uppercase())
        .collect();
    let question = Question {
        method: "DESCRIBE",
        uri: &url,
        headers: &[("Accept", "application/sdp")],
    };
    let answer = connection.ask(&question, &mut |_, _| {}).await?;
    if !answer.is_success() {
        return Err(connection.refusal(&answer, "DESCRIBE"));
    }
    let description = sdp::parse(&String::from_utf8_lossy(&answer.body)).ok_or_else(|| {
        Fault::AnswerNotUnderstood {
            asked: "DESCRIBE".to_owned(),
            answer: "no description of the streams".to_owned(),
        }
    })?;
    let base = ["Content-Base", "Content-Location"]
        .into_iter()
        .find_map(|name| answer.header(name).and_then(given))
        .unwrap_or(url);
    let aggregate = resolve(&base, description.control.as_deref()).unwrap_or_else(|| base.clone());
    Ok(Described {
        connection,
        target: Arc::clone(target),
        base,
        aggregate,
        known,
        tracks: description.tracks,
    })
}

impl Described {
    /// All streams the camera described, also those no session can be made of: see
    /// [`Track::is_supported`].
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// The first H.264 or H.265 stream.
    pub fn video(&self) -> Result<Track, DriverError> {
        let is_video = |track: &&Track| track.kind == TrackKind::Video && track.is_supported();
        let video = self.tracks.iter().find(is_video);
        video.cloned().ok_or_else(|| {
            let names: Vec<&str> = self
                .tracks
                .iter()
                .filter(|track| track.kind == TrackKind::Video)
                .map(|track| track.encoding.as_str())
                .collect();
            self.target.error(
                unsupported(&self.target, TrackKind::Video, &names.join(", ")),
                Step::SetUp,
            )
        })
    }

    /// The certificate the camera showed, when the connection is encrypted.
    pub fn certificate(&self) -> Option<&Fingerprint> {
        self.connection.certificate.as_ref()
    }

    /// The one it is connected with. After [`crate::connect_encrypted`] it is the way that worked:
    /// whoever tries that first the next time saves the other try.
    pub fn transport(&self) -> Transport {
        self.target.transport
    }

    /// How the camera wanted us to sign in. With `SignIn::Basic` anybody in the network can read
    /// the password: the caller warns.
    pub fn sign_in(&self) -> SignIn {
        self.connection.sign_in()
    }

    /// Makes a stream ready, be it video, sound or metadata: set up, kept alive, nothing sent.
    /// Each session has one stream and a connection of its own.
    ///
    /// A camera that knows PAUSE is asked to PLAY and at once to PAUSE. So its encoder is
    /// running for the first start, and it is certain that PAUSE works. Where it does not, the
    /// session is closed and set up again, and so after each pause. Over UDP this also shows
    /// whether packets arrive; when they do not, the session changes to TCP here.
    pub async fn prepare(self, track: &Track, sink: Arc<dyn Sink>) -> Result<Session, DriverError> {
        let target = Arc::clone(&self.target);
        let ready = async {
            let mut link = self.link(track).await?;
            link.rehearse().await?;
            Session::hold(link, track, sink)
        };
        ready
            .await
            .map_err(|trouble| target.error(trouble.into_fault(), Step::SetUp))
    }

    /// Sets the stream up and starts it at once, for a camera that keeps no ready session.
    pub async fn start(
        self,
        track: &Track,
        sink: Arc<dyn Sink>,
        limit: Duration,
    ) -> Result<(Session, Started), DriverError> {
        let target = Arc::clone(&self.target);
        let ready = async {
            let link = self.link(track).await?;
            Session::hold(link, track, sink)
        };
        let mut session = ready
            .await
            .map_err(|trouble| target.error(trouble.into_fault(), Step::SetUp))?;
        let started = session.start(limit).await?;
        Ok((session, started))
    }

    async fn link(self, track: &Track) -> Result<Link, Trouble> {
        let url = resolve(&self.base, track.control.as_deref());
        let url = url.ok_or_else(|| {
            Trouble::Over(Fault::AnswerNotUnderstood {
                asked: "DESCRIBE".to_owned(),
                answer: "the address of the stream cannot be used".to_owned(),
            })
        })?;
        Link::set_up(
            self.connection,
            self.target,
            url,
            self.aggregate,
            &self.known,
        )
        .await
    }
}

fn unsupported(target: &Target, kind: TrackKind, codec: &str) -> Fault {
    let supported: &[&str] = match kind {
        TrackKind::Sound => &["G.711", "AAC", "Opus"],
        TrackKind::Metadata => &["vnd.onvif.metadata"],
        TrackKind::Video | TrackKind::Other => &["H.264", "H.265"],
    };
    let codec = if codec.is_empty() {
        "a format without a name"
    } else {
        codec
    };
    Fault::StreamCodecUnsupported {
        stream: target.stream.clone(),
        codec: codec.to_owned(),
        supported: supported.iter().map(|name| (*name).to_owned()).collect(),
    }
}

/// A stream that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// How to decode the first frame. Each frame carries its own.
    pub config: Arc<StreamConfig>,
    /// From the call to the first frame, which is a key frame. For metadata: until the camera
    /// said yes, because it may have nothing to tell for hours.
    pub first_frame: Duration,
}

/// What a session counted since it exists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Frames the sink took.
    pub frames: u64,
    /// Packets the camera sent and we never got.
    pub lost_packets: u64,
    /// Whole frames not handed over, because the sink refused or a key frame had to come first.
    pub left_out: u64,
}

/// What the task and the one who holds the session both see.
struct Shared {
    target: Arc<Target>,
    frames: AtomicU64,
    lost_packets: AtomicU64,
    left_out: AtomicU64,
    /// PAUSE works.
    pausable: AtomicBool,
    in_use: Mutex<InUse>,
    /// It stays the same: a new connection that shows another one is refused.
    certificate: Option<Fingerprint>,
    ended: OnceLock<DriverError>,
}

impl Shared {
    /// Held for a moment only, never across a wait.
    fn in_use(&self) -> MutexGuard<'_, InUse> {
        self.in_use.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One stream, ready or running. A task of its own keeps it alive; dropping the session ends
/// that task, which first says goodbye to the camera.
pub struct Session {
    commands: mpsc::Sender<Command>,
    task: JoinHandle<()>,
    shared: Arc<Shared>,
}

impl Session {
    fn hold(link: Link, track: &Track, sink: Arc<dyn Sink>) -> Result<Self, Trouble> {
        let target = Arc::clone(&link.target);
        let Some(assembler) = assembler(track) else {
            return Err(Trouble::Over(unsupported(
                &target,
                track.kind,
                &track.encoding,
            )));
        };
        let shared = Arc::new(Shared {
            target,
            frames: AtomicU64::new(0),
            lost_packets: AtomicU64::new(0),
            left_out: AtomicU64::new(0),
            pausable: AtomicBool::new(link.pausable),
            in_use: Mutex::new(link.in_use.clone()),
            certificate: link.connection.certificate.clone(),
            ended: OnceLock::new(),
        });
        let delivery = Delivery::new(assembler, track, sink, Arc::clone(&shared));
        let (commands, inbox) = mpsc::channel(1);
        let actor = Actor::new(link, delivery, inbox, Arc::clone(&shared));
        Ok(Self {
            commands,
            task: tokio::spawn(actor.run()),
            shared,
        })
    }

    /// Lets the frames flow into the sink, the first of them a key frame, and answers when that
    /// one came. Without it within `limit` the session is ready again and the error says what is
    /// missing. Dropping the future pauses the stream.
    pub async fn start(&mut self, limit: Duration) -> Result<Started, DriverError> {
        self.command(|reply| Command::Start { limit, reply }).await
    }

    /// Stops the frames; the session is ready again.
    pub async fn pause(&mut self) -> Result<(), DriverError> {
        self.command(Command::Pause).await
    }

    /// Asks the camera for a key frame, by RTCP. It does not say whether it will send one. The
    /// stream must be running.
    pub async fn key_frame(&mut self) -> Result<(), DriverError> {
        self.command(Command::KeyFrame).await
    }

    /// Ends the session in the camera and waits for that, no longer than for any answer.
    pub async fn end(self) {
        let Self {
            commands,
            mut task,
            shared,
        } = self;
        drop(commands);
        if timeout(shared.target.limits.answer, &mut task)
            .await
            .is_err()
        {
            task.abort();
        }
    }

    /// What the next start has to do.
    pub fn start_way(&self) -> StartWay {
        if self.shared.pausable.load(Ordering::Relaxed) {
            StartWay::Play
        } else {
            StartWay::Setup
        }
    }

    /// How the frames come, and why not as they were set to. It may change with a start.
    pub fn transport(&self) -> InUse {
        self.shared.in_use().clone()
    }

    /// The certificate the camera showed, when the connection is encrypted.
    pub fn certificate(&self) -> Option<&Fingerprint> {
        self.shared.certificate.as_ref()
    }

    pub fn counts(&self) -> Counts {
        Counts {
            frames: self.shared.frames.load(Ordering::Relaxed),
            lost_packets: self.shared.lost_packets.load(Ordering::Relaxed),
            left_out: self.shared.left_out.load(Ordering::Relaxed),
        }
    }

    async fn command<T>(
        &mut self,
        command: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, DriverError> {
        let (reply, answer) = oneshot::channel();
        if self.commands.send(command(reply)).await.is_ok()
            && let Ok(answer) = answer.await
        {
            return answer;
        }
        // The session is over. Its task has set the reason or is about to.
        if !self.task.is_finished() {
            let limit = self.shared.target.limits.answer;
            // Whether it ended or not is seen below.
            let _ = timeout(limit, &mut self.task).await;
        }
        Err(self.shared.ended.get().cloned().unwrap_or_else(|| {
            let fault = Fault::Internal {
                r#where: "the task of an RTSP session".to_owned(),
            };
            self.shared.target.error(fault, Step::InUse)
        }))
    }
}
