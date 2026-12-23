//! One media connection: who it is for, its tracks, and what is said about each of them. The
//! pictures themselves are sent by the tasks of the tracks.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bh_http::Request;
use bh_http::ws::{Message, WebSocket, code};
use bh_log::scrub;
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::SensorId;
use tokio::time::{MissedTickBehavior, interval, timeout};

use super::message::{
    Ask, Person, Say, Wanted, Way, no_hello, no_tickets, not_open, not_ours, read, text,
    too_many_tracks, unknown_camera,
};
use super::out::{Common, Out};
use super::state::{Told, of_track};
use super::track::{Credit, Order, Track};
use super::{Media, Task, moves, stamp};

const HELLO_LIMIT: Duration = Duration::from_secs(10);
const MOST_TRACKS: usize = 256;
/// How often is looked whether there is something new to say.
const LOOK: Duration = Duration::from_millis(500);
/// Whoever hears nothing for much longer takes the connection for broken.
const STATE_EVERY: Duration = Duration::from_secs(4);
/// A close with this number has the code of the error as its reason.
const REFUSED: u16 = 4000;

struct Session {
    media: Media,
    socket: WebSocket,
    tracks: BTreeMap<u16, Open>,
    common: Arc<Common>,
}

struct Open {
    track: Track,
    told: Option<(Told, Instant)>,
    /// Says what moves, while the viewer wants it.
    motion: Option<Task>,
}

pub(super) async fn serve(media: Media, request: Request, mut socket: WebSocket) {
    let shown = request.caller().fingerprint().cloned();
    if !media.is_let_in(shown.as_ref()) {
        return refuse(socket, not_ours()).await;
    }
    let person = match timeout(HELLO_LIMIT, socket.receive()).await {
        Ok(Ok(first)) => greet(&first),
        Ok(Err(_)) => return,
        Err(_) => Err(no_hello()),
    };
    let person = match person {
        Ok(person) => person,
        Err(why) => return refuse(socket, why).await,
    };
    let who = scrub(&person.name);
    bh_log::debug!(
        "A media connection for {who} ({}) began.",
        scrub(&person.id)
    );
    let session = Session {
        media,
        socket,
        tracks: BTreeMap::new(),
        common: Arc::default(),
    };
    session.run(shown.as_ref()).await;
    bh_log::debug!("The media connection for {who} ended.");
}

/// Who the connection is for. The management server says it; a ticket that it signed will say
/// it for whoever comes directly, and is checked here.
fn greet(first: &Message) -> Result<Person, ApiError> {
    let Message::Text(first) = first else {
        return Err(no_hello());
    };
    match read(first)? {
        Ask::Hello { user } => Ok(user),
        Ask::Ticket {} => Err(no_tickets()),
        _ => Err(no_hello()),
    }
}

async fn refuse(socket: WebSocket, error: ApiError) {
    bh_log::warn!("A media connection was refused: {}", error.error);
    let code = error.code.clone();
    let say = Say::Error {
        track: None,
        req: None,
        kind: None,
        error,
    };
    // Whoever is gone already hears nothing.
    let _ = socket.try_send(Message::Text(text(&say)));
    socket.close(REFUSED, &code).await;
}

impl Session {
    async fn run(mut self, shown: Option<&Fingerprint>) {
        let stop = self.media.stop.clone();
        let mut look = interval(LOOK);
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = stop.wait() => {
                    self.tracks.clear();
                    self.socket.close(code::GOING_AWAY, "the service stops").await;
                    return;
                }
                message = self.socket.receive() => match message {
                    Ok(Message::Text(message)) => match read(&message) {
                        Ok(ask) => self.take(ask),
                        Err(why) => return refuse(self.socket, why).await,
                    },
                    // Nothing comes in this form yet.
                    Ok(Message::Binary(_)) => {}
                    Err(_) => return,
                },
                _ = look.tick() => {
                    // It may have been given another management server meanwhile.
                    if !self.media.is_let_in(shown) {
                        return refuse(self.socket, not_ours()).await;
                    }
                    self.tell();
                }
            }
        }
    }

    fn take(&mut self, ask: Ask) {
        match ask {
            // Said once, and then it stays.
            Ask::Hello { .. } | Ask::Ticket {} => {}
            Ask::Open {
                track,
                sensor,
                stream,
                width,
            } => self.open(track, &sensor, (stream, width)),
            Ask::Live { req, tracks } => self.order(req, &tracks, || Ok(Order::Live { req })),
            Ask::Goto {
                req,
                tracks,
                at,
                frames,
            } => self.order(req, &tracks, || {
                let at = stamp::read(&at)?;
                Ok(Order::Goto { req, at, frames })
            }),
            Ask::Play {
                req,
                tracks,
                from,
                direction,
                frames,
            } => self.play(req, &tracks, &from, (direction, frames)),
            Ask::Parts {
                tracks,
                sound,
                metadata,
                from,
            } => self.want(&tracks, (sound, metadata), from.as_deref()),
            Ask::Motion { tracks, on } => self.motion(&tracks, on),
            Ask::More { track, bytes } => {
                let meant = |number: &u16| track.is_none_or(|track| track == *number);
                for (_, open) in self.tracks.iter().filter(|(number, _)| meant(number)) {
                    open.track.more(bytes);
                }
            }
            Ask::Stop { tracks } => self.tracks.retain(|number, _| !tracks.contains(number)),
            Ask::Shown { track, ms } => {
                if let Some(open) = self.tracks.get(&track) {
                    let sensor = open.track.sensor.as_str();
                    bh_log::debug!("The first picture of {sensor} was there after {ms} ms.");
                }
            }
        }
    }

    fn open(&mut self, number: u16, sensor: &str, look: (Wanted, u32)) {
        // Whatever was in this place ends.
        self.tracks.remove(&number);
        let sensor = match SensorId::parse(sensor) {
            Ok(sensor) => sensor,
            Err(broken) => return self.error(number, None, broken.api_error()),
        };
        if self.media.cameras.camera(&sensor).is_none() {
            return self.error(number, None, unknown_camera(&sensor));
        }
        if self.tracks.len() >= MOST_TRACKS {
            return self.error(number, None, too_many_tracks(MOST_TRACKS));
        }
        let out = (number, self.socket.sender(), self.common.clone());
        let track = Track::open(&self.media.cameras, sensor, look, out);
        let open = Open {
            track,
            told: None,
            motion: None,
        };
        self.tracks.insert(number, open);
        self.tell();
    }

    fn play(
        &mut self,
        req: u32,
        tracks: &[u16],
        from: &str,
        (way, frames): (Way, super::message::Frames),
    ) {
        self.order(req, tracks, || {
            Ok(Order::Play {
                req,
                from: stamp::read(from)?,
                way,
                frames,
                credit: Arc::new(Credit::default()),
            })
        });
    }

    fn want(&self, tracks: &[u16], (sound, metadata): (bool, bool), from: Option<&str>) {
        for number in tracks {
            let Some(open) = self.tracks.get(number) else {
                self.error(*number, None, not_open(*number));
                continue;
            };
            match from.map(stamp::read).transpose() {
                Ok(from) => open.track.beside.want(sound, metadata, from),
                Err(why) => self.error(*number, None, why),
            }
        }
    }

    fn motion(&mut self, tracks: &[u16], on: bool) {
        for number in tracks {
            let Some(open) = self.tracks.get_mut(number) else {
                self.error(*number, None, not_open(*number));
                continue;
            };
            if !on {
                open.motion = None;
            } else if open.motion.is_none() {
                let out = Out::new(*number, self.socket.sender(), self.common.clone());
                let (cameras, sensor) = (self.media.cameras.clone(), open.track.sensor.clone());
                open.motion = Some(moves::start(cameras, sensor, out));
            }
        }
    }

    fn order(&self, req: u32, tracks: &[u16], order: impl Fn() -> Result<Order, ApiError>) {
        for number in tracks {
            let Some(open) = self.tracks.get(number) else {
                self.error(*number, Some(req), not_open(*number));
                continue;
            };
            match order() {
                Ok(order) => open.track.order(order),
                Err(why) => self.error(*number, Some(req), why),
            }
        }
    }

    fn error(&self, track: u16, req: Option<u32>, error: ApiError) {
        let say = Say::Error {
            track: Some(track),
            req,
            kind: None,
            error,
        };
        // One that is too slow for a sentence has other worries, and one that is gone hears none.
        let _ = self.socket.try_send(Message::Text(text(&say)));
    }

    /// Says what changed, and everything again after a while.
    fn tell(&mut self) {
        for (number, open) in &mut self.tracks {
            let track = &open.track;
            let look = (track.wanted, track.width);
            let cameras = &self.media.cameras;
            let Some(now) = of_track(cameras, (*number, &track.sensor), look, &track.beside) else {
                continue;
            };
            let is_due = open.told.as_ref().is_none_or(|(before, since)| {
                since.elapsed() >= STATE_EVERY || now.is_news(before)
            });
            if !is_due {
                continue;
            }
            let say = Say::State(Box::new(now.clone()));
            // What does not fit now is said the next time.
            if self.socket.try_send(Message::Text(text(&say))).is_ok() {
                open.told = Some((now, Instant::now()));
            }
        }
    }
}
