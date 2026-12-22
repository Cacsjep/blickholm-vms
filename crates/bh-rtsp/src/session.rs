//! What a caller holds: a camera that was signed in to and described, then one of its streams,
//! ready or running.

mod actor;
mod delivery;
mod link;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bh_driver::{DriverError, Fault, SignIn, Sink, StartWay, Step};
use bh_media::StreamConfig;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::connection::{Connection, Question};
use crate::sdp::{self, Track, TrackKind};
use crate::target::Target;
use crate::url::{given, resolve};
use actor::{Actor, Command, Reply};
use delivery::Delivery;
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

/// Connects, signs in when the camera asks for it, and reads which streams there are.
pub async fn connect(target: Target) -> Result<Described, DriverError> {
    let target = Arc::new(target);
    let connection = Connection::open(&target)
        .await
        .map_err(|fault| target.error(fault, Step::Find))?;
    describe(connection, &target)
        .await
        .map_err(|fault| target.error(fault, Step::ReadStreams))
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
    /// All streams the camera described, also those no session can be made of yet.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// The first H.264 or H.265 stream.
    pub fn video(&self) -> Result<Track, DriverError> {
        let video = self.tracks.iter().find(|track| track.is_supported());
        video.cloned().ok_or_else(|| {
            let names: Vec<&str> = self
                .tracks
                .iter()
                .filter(|track| track.kind == TrackKind::Video)
                .map(|track| track.encoding.as_str())
                .collect();
            self.target
                .error(unsupported(&self.target, &names.join(", ")), Step::SetUp)
        })
    }

    /// How the camera wanted us to sign in. With `SignIn::Basic` anybody in the network can read
    /// the password: the caller warns.
    pub fn sign_in(&self) -> SignIn {
        self.connection.signer.used()
    }

    /// Makes the stream ready: set up, kept alive, nothing sent.
    ///
    /// A camera that knows PAUSE is asked to PLAY and at once to PAUSE. So its encoder is
    /// running for the first start, and it is certain that PAUSE works. Where it does not, the
    /// session is closed and set up again, and so after each pause.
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

fn unsupported(target: &Target, codec: &str) -> Fault {
    let codec = if codec.is_empty() {
        "a format without a name"
    } else {
        codec
    };
    Fault::StreamCodecUnsupported {
        stream: target.stream.clone(),
        codec: codec.to_owned(),
        supported: vec!["H.264".to_owned(), "H.265".to_owned()],
    }
}

/// A stream that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// Codec, size and parameter sets of the first frame. Each frame carries its own.
    pub config: Arc<StreamConfig>,
    /// From the call to the first frame, which is a key frame.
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
    ended: OnceLock<DriverError>,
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
        let Some((codec, rate)) = track.supported() else {
            return Err(Trouble::Over(unsupported(&target, &track.encoding)));
        };
        let shared = Arc::new(Shared {
            target,
            frames: AtomicU64::new(0),
            lost_packets: AtomicU64::new(0),
            left_out: AtomicU64::new(0),
            pausable: AtomicBool::new(link.pausable),
            ended: OnceLock::new(),
        });
        let delivery = Delivery::new(codec, rate, track, sink, Arc::clone(&shared));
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
