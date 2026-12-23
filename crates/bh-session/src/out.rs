//! The sending end of one track, one for its video and one for each part beside it: set-ups,
//! frames and what is said about it.

use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use bh_archive::PartKind;
use bh_http::ws::{Message, SendError, Sender};
use bh_media::{Flags, FrameHeader, FrameKind, StreamConfig, UtcMicros};
use bh_model::error::ApiError;

use super::codec::setup;
use super::message::{Say, text};

/// Why an answer ended before its time.
#[derive(Debug)]
pub(super) enum Ended {
    /// The connection is over, or another request came.
    Over,
    Failed(ApiError),
}

impl From<ApiError> for Ended {
    fn from(why: ApiError) -> Self {
        Self::Failed(why)
    }
}

/// What the tracks of a connection share.
#[derive(Default)]
pub(super) struct Common {
    /// The last number of a set-up.
    numbers: AtomicU32,
    /// How many frames wait for room in the line.
    waiting: AtomicUsize,
}

/// One that waits, for as long as it is kept.
struct Waits<'a>(&'a Common);

impl<'a> Waits<'a> {
    fn new(common: &'a Common) -> Self {
        common.waiting.fetch_add(1, Ordering::Relaxed);
        Self(common)
    }
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) struct Out {
    pub(super) track: u16,
    /// `None`: the video.
    part: Option<PartKind>,
    sender: Sender,
    common: Arc<Common>,
    config: Option<(u32, Arc<StreamConfig>)>,
    sequence: u32,
}

/// A frame, also one of sound or metadata.
pub(super) struct Picture<'a> {
    pub(super) request: u32,
    pub(super) flags: Flags,
    pub(super) time: UtcMicros,
    pub(super) duration_micros: u32,
    pub(super) config: &'a Arc<StreamConfig>,
    pub(super) data: &'a [u8],
}

impl Out {
    pub(super) fn new(track: u16, sender: Sender, common: Arc<Common>) -> Self {
        Self {
            track,
            part: None,
            sender,
            common,
            config: None,
            sequence: 0,
        }
    }

    /// Another one for a part of the same track.
    pub(super) fn beside(&self, part: PartKind) -> Self {
        Self {
            part: Some(part),
            ..Self::new(self.track, self.sender.clone(), self.common.clone())
        }
    }

    /// Waits while the line is full.
    pub(super) async fn say(&self, say: Say) -> Result<(), Ended> {
        let message = Message::Text(text(&say));
        self.sender.send(message).await.map_err(|_| Ended::Over)
    }

    pub(super) async fn error(&mut self, req: u32, error: ApiError) -> Result<(), Ended> {
        // The page forgets an error with the next set-up, so that has to come again.
        self.config = None;
        self.say(Say::Error {
            track: Some(self.track),
            req: Some(req),
            kind: self.part.map(PartKind::as_str),
            error,
        })
        .await
    }

    /// Sends one frame, and before it its set-up when that is another one. Waits while the line
    /// is full.
    pub(super) async fn picture(&mut self, picture: Picture<'_>) -> Result<(), Ended> {
        let config = match self.known(picture.config) {
            Some(number) => number,
            None => {
                let (number, say) = self.describe(picture.config)?;
                self.say(say).await?;
                self.config = Some((number, picture.config.clone()));
                number
            }
        };
        let Some(message) = self.message(&picture, config) else {
            return Ok(());
        };
        let mut sending = pin!(self.sender.send(message));
        let at_once = tokio::select! {
            biased;
            sent = &mut sending => Some(sent),
            () = std::future::ready(()) => None,
        };
        let sent = match at_once {
            Some(sent) => sent,
            None => {
                let _waits = Waits::new(&self.common);
                sending.await
            }
        };
        sent.map_err(|_| Ended::Over)
    }

    /// Sends one frame if the line takes it now. `false`: it was left out. A picture that waits
    /// goes first, so nothing is squeezed in before it.
    pub(super) fn offer(&mut self, picture: &Picture<'_>) -> Result<bool, Ended> {
        let config = match self.known(picture.config) {
            Some(number) => number,
            None => {
                let (number, say) = self.describe(picture.config)?;
                if !self.put(Message::Text(text(&say)))? {
                    return Ok(self.skip());
                }
                self.config = Some((number, picture.config.clone()));
                number
            }
        };
        match self.message(picture, config) {
            Some(message) => self.put(message),
            None => Ok(true),
        }
    }

    /// Says it if the line takes it now. `false`: it was left out, as everything beside the video.
    pub(super) fn offer_say(&self, say: &Say) -> Result<bool, Ended> {
        self.put(Message::Text(text(say)))
    }

    /// A hole in the numbers shows the page that something was left out.
    fn skip(&mut self) -> bool {
        self.sequence = self.sequence.wrapping_add(1);
        false
    }

    fn put(&self, message: Message) -> Result<bool, Ended> {
        if self.common.waiting.load(Ordering::Relaxed) > 0 {
            return Ok(false);
        }
        match self.sender.try_send(message) {
            Ok(()) => Ok(true),
            Err(SendError::Behind) => Ok(false),
            Err(SendError::Closed) => Err(Ended::Over),
        }
    }

    fn message(&mut self, picture: &Picture<'_>, config: u32) -> Option<Message> {
        let header = FrameHeader {
            kind: match self.part {
                None => FrameKind::Video,
                Some(PartKind::Sound) => FrameKind::Sound,
                Some(PartKind::Metadata) => FrameKind::Metadata,
            },
            flags: picture.flags,
            track: self.track,
            request: picture.request,
            time: picture.time,
            duration_micros: picture.duration_micros,
            config,
            length: u32::try_from(picture.data.len()).unwrap_or(u32::MAX),
            sequence: self.sequence,
        };
        let mut message = match header.to_bytes() {
            Ok(header) => header.to_vec(),
            Err(why) => {
                bh_log::warn!("A frame was left out: {why}");
                return None;
            }
        };
        message.extend_from_slice(picture.data);
        self.sequence = self.sequence.wrapping_add(1);
        Some(Message::Binary(message))
    }

    fn known(&self, config: &Arc<StreamConfig>) -> Option<u32> {
        let (number, known) = self.config.as_ref()?;
        (Arc::ptr_eq(known, config) || known == config).then_some(*number)
    }

    fn describe(&self, config: &StreamConfig) -> Result<(u32, Say), ApiError> {
        let setup = setup(config)?;
        let numbers = &self.common.numbers;
        let number = numbers.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let say = Say::Config {
            track: self.track,
            config: number,
            kind: self.part.map_or("video", PartKind::as_str),
            setup,
        };
        Ok((number, say))
    }
}
