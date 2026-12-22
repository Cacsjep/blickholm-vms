//! The task that owns a session: it alone reads and writes the connection, keeps the session
//! alive, and ends with the one who holds it.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bh_driver::{DriverError, Fault, Step, Transport};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until};

use super::delivery::Delivery;
use super::link::{Link, Trouble};
use super::{Shared, Started};
use crate::connection::seconds;
use crate::message::{Incoming, Message, Start};
use crate::rtcp;

pub(super) type Reply<T> = oneshot::Sender<Result<T, DriverError>>;

pub(super) enum Command {
    Start {
        limit: Duration,
        reply: Reply<Started>,
    },
    Pause(Reply<()>),
    KeyFrame(Reply<()>),
}

/// A start whose first frame has not come yet.
struct Starting {
    reply: Reply<Started>,
    began: Instant,
    limit: Duration,
    asked_for_key_frame: bool,
}

enum State {
    Ready,
    Playing(Option<Starting>),
}

/// A sign of life the camera has not answered yet.
struct Waiting {
    cseq: u32,
    since: Instant,
    /// How often it went out signed.
    signed: u32,
}

enum Event {
    Command(Command),
    Incoming(Result<Incoming, Fault>),
    Time,
}

pub(super) struct Actor {
    link: Link,
    delivery: Delivery,
    inbox: mpsc::Receiver<Command>,
    shared: Arc<Shared>,
    state: State,
    /// Since when the session is ready, or was started.
    since: Instant,
    alive_at: Instant,
    waiting: Option<Waiting>,
    last_start: Option<Duration>,
}

impl Actor {
    pub fn new(
        link: Link,
        delivery: Delivery,
        inbox: mpsc::Receiver<Command>,
        shared: Arc<Shared>,
    ) -> Self {
        let now = Instant::now();
        Self {
            alive_at: now + link.alive,
            link,
            delivery,
            inbox,
            shared,
            state: State::Ready,
            since: now,
            waiting: None,
            last_start: None,
        }
    }

    /// Until the session is given back or fails. Who still waits for an answer then finds the
    /// reason in `shared`.
    pub async fn run(mut self) {
        let Err(fault) = self.work().await else {
            self.link.tear_down().await;
            return;
        };
        let error = self.shared.target.error(self.named(fault), Step::InUse);
        bh_log::debug!(
            "{}: the RTSP session is over: {error}",
            self.shared.target.at.address
        );
        // It is set here only.
        let _ = self.shared.ended.set(error.clone());
        self.delivery.sink.ended(error);
    }

    async fn work(&mut self) -> Result<(), Fault> {
        loop {
            let wake = self.wake_at();
            let event = tokio::select! {
                command = self.inbox.recv() => match command {
                    Some(command) => Event::Command(command),
                    None => return Ok(()),
                },
                incoming = self.link.connection.receive() => Event::Incoming(incoming),
                () = sleep_until(wake) => Event::Time,
            };
            match event {
                Event::Command(command) => self.command(command).await?,
                Event::Incoming(incoming) => match incoming? {
                    Incoming::Packet { channel, at } => {
                        if let State::Playing(_) = self.state {
                            self.delivery
                                .packet(channel, self.link.connection.bytes(at));
                            self.follow_start().await?;
                        }
                    }
                    Incoming::Message(message) => self.message(&message).await?,
                },
                Event::Time => self.time().await?,
            }
        }
    }

    async fn command(&mut self, command: Command) -> Result<(), Fault> {
        match command {
            Command::Start { limit, reply } => self.start(limit, reply).await,
            Command::Pause(reply) => {
                if let State::Playing(_) = self.state {
                    self.rest().await?;
                }
                // Whoever gave up waiting gets what was asked for all the same.
                let _ = reply.send(Ok(()));
                Ok(())
            }
            Command::KeyFrame(reply) => {
                let answer = if let State::Playing(_) = self.state {
                    self.ask_for_key_frame().await?;
                    Ok(())
                } else {
                    let fault = Fault::Internal {
                        r#where: "a key frame was asked of a stream that does not run".to_owned(),
                    };
                    Err(self.shared.target.error(fault, Step::InUse))
                };
                let _ = reply.send(answer);
                Ok(())
            }
        }
    }

    async fn start(&mut self, limit: Duration, reply: Reply<Started>) -> Result<(), Fault> {
        let began = Instant::now();
        let was_ready = matches!(self.state, State::Ready);
        self.delivery.restart(self.link.channels.0);
        self.state = State::Playing(Some(Starting {
            reply,
            began,
            limit,
            asked_for_key_frame: false,
        }));
        self.since = began;
        if was_ready {
            let delivery = &mut self.delivery;
            let mut packets = |channel: u8, bytes: &[u8]| delivery.packet(channel, bytes);
            match self.link.play(&mut packets).await {
                Ok(()) => {}
                Err(Trouble::Over(fault)) => return Err(fault),
                Err(Trouble::Refused(fault)) => {
                    self.fail_start(fault);
                    self.state = State::Ready;
                    self.since = Instant::now();
                    return Ok(());
                }
            }
        }
        self.follow_start().await
    }

    fn fail_start(&mut self, fault: Fault) {
        if let State::Playing(starting) = &mut self.state
            && let Some(starting) = starting.take()
        {
            let error = self.shared.target.error(fault, Step::FirstFrame);
            let _ = starting.reply.send(Err(error));
        }
    }

    /// Answers a start when its first frame came, and asks for a key frame when the stream did
    /// not begin with one.
    async fn follow_start(&mut self) -> Result<(), Fault> {
        let State::Playing(starting) = &mut self.state else {
            return Ok(());
        };
        let Some(mut starting) = starting.take() else {
            return Ok(());
        };
        if starting.reply.is_closed() {
            return self.rest().await;
        }
        if let Some(config) = self.delivery.first.clone() {
            let first_frame = starting.began.elapsed();
            self.last_start = Some(first_frame);
            let started = Started {
                config,
                first_frame,
            };
            if starting.reply.send(Ok(started)).is_err() {
                return self.rest().await;
            }
            return Ok(());
        }
        let ask = !starting.asked_for_key_frame && self.delivery.waits_for_key_frame();
        starting.asked_for_key_frame |= ask;
        self.state = State::Playing(Some(starting));
        if ask {
            self.ask_for_key_frame().await?;
        }
        Ok(())
    }

    /// Back to ready. A start that still waits gets no answer; its caller is gone or was told.
    async fn rest(&mut self) -> Result<(), Fault> {
        self.state = State::Ready;
        self.waiting = None;
        let rested = self.link.rest().await;
        self.shared
            .pausable
            .store(self.link.pausable, Ordering::Relaxed);
        self.since = Instant::now();
        self.alive_at = self.since + self.link.alive;
        rested
    }

    async fn ask_for_key_frame(&mut self) -> Result<(), Fault> {
        let Some(source) = self.delivery.source else {
            return Ok(());
        };
        let packet = rtcp::picture_loss(source);
        let channel = self.link.channels.1;
        self.link.connection.send_packet(channel, &packet).await
    }

    /// When something is due next, if nothing happens before.
    fn wake_at(&self) -> Instant {
        let limits = &self.shared.target.limits;
        let due = match &self.state {
            State::Ready => self
                .waiting
                .as_ref()
                .map(|waiting| waiting.since + limits.answer),
            State::Playing(Some(starting)) => Some(starting.began + starting.limit),
            State::Playing(None) => Some(self.last_packet() + limits.silence),
        };
        due.map_or(self.alive_at, |due| due.min(self.alive_at))
    }

    fn last_packet(&self) -> Instant {
        self.delivery.last_packet.unwrap_or(self.since)
    }

    async fn time(&mut self) -> Result<(), Fault> {
        let now = Instant::now();
        let limits = self.shared.target.limits;
        match &self.state {
            State::Ready => {
                if let Some(waiting) = &self.waiting
                    && now >= waiting.since + limits.answer
                {
                    return Err(Fault::TimeoutRead {
                        asked: self.link.alive_by().to_owned(),
                        seconds: seconds(limits.answer),
                    });
                }
            }
            State::Playing(Some(starting)) => {
                if now >= starting.began + starting.limit {
                    let fault = self.no_first_frame(starting.limit);
                    self.fail_start(fault);
                    return self.rest().await;
                }
            }
            State::Playing(None) => {
                if now >= self.last_packet() + limits.silence {
                    return Err(Fault::StreamStopped {
                        stream: self.shared.target.stream.clone(),
                        seconds: seconds(limits.silence),
                        last: self.delivery.last_frame,
                    });
                }
            }
        }
        if now >= self.alive_at {
            self.stay_alive(0).await?;
            self.alive_at = now + self.link.alive;
        }
        Ok(())
    }

    fn no_first_frame(&self, limit: Duration) -> Fault {
        let (stream, seconds) = (self.shared.target.stream.clone(), seconds(limit));
        if self.delivery.is_unreadable() {
            Fault::AnswerNotUnderstood {
                asked: "PLAY".to_owned(),
                answer: "key frames without readable parameter sets".to_owned(),
            }
        } else if self.delivery.last_packet.is_some() {
            Fault::StreamNoKeyFrame { stream, seconds }
        } else {
            Fault::TimeoutFirstFrame {
                stream,
                transport: Transport::Tcp,
                seconds,
            }
        }
    }

    /// Tells the camera that we are still here. While the stream runs, a receiver report goes
    /// along, because some cameras wait for that instead.
    async fn stay_alive(&mut self, signed: u32) -> Result<(), Fault> {
        let cseq = self.link.stay_alive().await?;
        // The time counts from the first one that was not answered.
        let since = self
            .waiting
            .as_ref()
            .map_or_else(Instant::now, |waiting| waiting.since);
        self.waiting = Some(Waiting {
            cseq,
            since,
            signed,
        });
        if let State::Playing(_) = self.state
            && let Some(source) = self.delivery.source
        {
            let channel = self.link.channels.1;
            let report = rtcp::report(source);
            self.link.connection.send_packet(channel, &report).await?;
        }
        Ok(())
    }

    async fn message(&mut self, message: &Message) -> Result<(), Fault> {
        if let Start::Question { method } = &message.start {
            self.link.connection.reply(method, message.cseq()).await?;
            if method == "TEARDOWN" {
                return Err(self.link_ended("it closed the session"));
            }
            return Ok(());
        }
        let answers = |waiting: &mut Waiting| message.cseq().is_none_or(|c| c == waiting.cseq);
        let Some(mut waiting) = self.waiting.take_if(answers) else {
            return Ok(());
        };
        let connection = &mut self.link.connection;
        if connection.is_to_be_repeated(message, &mut waiting.signed)? {
            return self.stay_alive(waiting.signed).await;
        }
        match message.status() {
            454 => Err(self.link_ended("it no longer knows the session")),
            status if status >= 400 && self.link.get_parameter => {
                self.link.get_parameter = false;
                self.stay_alive(0).await
            }
            // Any other answer is a sign of life, too.
            _ => Ok(()),
        }
    }

    fn link_ended(&self, reason: &str) -> Fault {
        Fault::StreamEnded {
            stream: self.shared.target.stream.clone(),
            reason: Some(reason.to_owned()),
        }
    }

    /// A ready session that is lost has a code of its own.
    fn named(&self, fault: Fault) -> Fault {
        if let State::Playing(_) = self.state {
            return fault;
        }
        let reason = match fault {
            Fault::NetLost { reason } | Fault::StreamEnded { reason, .. } => reason,
            Fault::TimeoutRead { asked, seconds } => {
                Some(format!("no answer to {asked} within {seconds} s"))
            }
            other => return other,
        };
        let start = self.last_start.map(|time| time.as_millis());
        Fault::StreamReadyLost {
            stream: self.shared.target.stream.clone(),
            seconds: seconds(self.since.elapsed()),
            reason,
            start: start.and_then(|millis| u32::try_from(millis).ok()),
        }
    }
}
