//! The sending end of one track: its set-ups, its frames and what is said about it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bh_http::ws::{Message, Sender};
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

pub(super) struct Out {
    pub(super) track: u16,
    sender: Sender,
    /// The last number of a set-up; the tracks of a connection share it.
    numbers: Arc<AtomicU32>,
    config: Option<(u32, Arc<StreamConfig>)>,
    sequence: u32,
}

pub(super) struct Picture<'a> {
    pub(super) request: u32,
    pub(super) flags: Flags,
    pub(super) time: UtcMicros,
    pub(super) duration_micros: u32,
    pub(super) config: &'a Arc<StreamConfig>,
    pub(super) data: &'a [u8],
}

impl Out {
    pub(super) fn new(track: u16, sender: Sender, numbers: Arc<AtomicU32>) -> Self {
        Self {
            track,
            sender,
            numbers,
            config: None,
            sequence: 0,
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
        let (track, req) = (Some(self.track), Some(req));
        self.say(Say::Error { track, req, error }).await
    }

    /// Sends one picture, and before it its set-up when that is another one.
    pub(super) async fn picture(&mut self, picture: Picture<'_>) -> Result<(), Ended> {
        let config = self.config(picture.config).await?;
        let header = FrameHeader {
            kind: FrameKind::Video,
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
                bh_log::warn!("A picture was left out: {why}");
                return Ok(());
            }
        };
        message.extend_from_slice(picture.data);
        self.sequence = self.sequence.wrapping_add(1);
        let sending = self.sender.send(Message::Binary(message));
        sending.await.map_err(|_| Ended::Over)
    }

    async fn config(&mut self, config: &Arc<StreamConfig>) -> Result<u32, Ended> {
        if let Some((number, known)) = &self.config
            && (Arc::ptr_eq(known, config) || known == config)
        {
            return Ok(*number);
        }
        let made = setup(config)?;
        let number = self.numbers.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        self.say(Say::Config {
            track: self.track,
            config: number,
            kind: "video",
            codec: made.codec,
            description: made.description,
            width: made.width,
            height: made.height,
        })
        .await?;
        self.config = Some((number, config.clone()));
        Ok(number)
    }
}
