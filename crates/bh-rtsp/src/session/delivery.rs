//! From the packets of the connection to the sink.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use bh_driver::{Sink, Take};
use bh_media::{Codec, StreamConfig, UtcMicros};
use tokio::time::Instant;

use super::Shared;
use crate::assemble::Assembler;
use crate::rtp;
use crate::sdp::Track;

pub(super) struct Delivery {
    assembler: Assembler,
    payload_type: u8,
    channel: u8,
    pub sink: Arc<dyn Sink>,
    shared: Arc<Shared>,
    /// How many frames were left out before this start.
    left_out_before: u64,
    /// The configuration of the first frame since the start.
    pub first: Option<Arc<StreamConfig>>,
    /// Since the start.
    pub last_packet: Option<Instant>,
    pub last_frame: Option<UtcMicros>,
    /// The number the camera calls the stream by.
    pub source: Option<u32>,
}

impl Delivery {
    pub fn new(
        codec: Codec,
        rate: NonZeroU32,
        track: &Track,
        sink: Arc<dyn Sink>,
        shared: Arc<Shared>,
    ) -> Self {
        Self {
            assembler: Assembler::new(codec, rate, track.config.clone()),
            payload_type: track.payload_type,
            channel: 0,
            sink,
            shared,
            left_out_before: 0,
            first: None,
            last_packet: None,
            last_frame: None,
            source: None,
        }
    }

    /// Before each start.
    pub fn restart(&mut self, channel: u8) {
        self.assembler.restart();
        self.channel = channel;
        self.left_out_before = self.assembler.left_out;
        self.first = None;
        self.last_packet = None;
    }

    /// The stream began in the middle of a GOP.
    pub fn waits_for_key_frame(&self) -> bool {
        self.first.is_none() && self.assembler.left_out > self.left_out_before
    }

    /// Key frames come, but not how to decode them.
    pub fn is_unreadable(&self) -> bool {
        self.assembler.unreadable
    }

    pub fn packet(&mut self, channel: u8, bytes: &[u8]) {
        if channel != self.channel {
            return;
        }
        let packet = rtp::parse(bytes).filter(|packet| packet.payload_type == self.payload_type);
        // Without a clock after 1970 a frame has no time, and nothing could be recorded.
        let (Some(packet), Some(now)) = (packet, now()) else {
            return;
        };
        self.last_packet = Some(Instant::now());
        self.source = Some(packet.source);
        for frame in self.assembler.packet(&packet, now) {
            self.last_frame = Some(now);
            if self.first.is_none() {
                self.first = Some(Arc::clone(frame.config()));
            }
            if self.sink.frame(Arc::new(frame)) == Take::Refused {
                self.assembler.left_out = self.assembler.left_out.saturating_add(1);
                self.assembler.need_key_frame();
                break;
            }
            self.shared.frames.fetch_add(1, Ordering::Relaxed);
        }
        let shared = &self.shared;
        shared
            .lost_packets
            .store(self.assembler.lost_ever, Ordering::Relaxed);
        shared
            .left_out
            .store(self.assembler.left_out, Ordering::Relaxed);
    }
}

/// The clock of this computer, the only one that counts.
fn now() -> Option<UtcMicros> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    UtcMicros::new(i64::try_from(since.as_micros()).ok()?).ok()
}
