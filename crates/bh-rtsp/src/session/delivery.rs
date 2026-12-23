//! From the packets of the camera to the sink.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use bh_driver::{Sink, Take};
use bh_media::{FrameKind, StreamConfig, UtcMicros};
use bh_rtp::sdp::Track;
use bh_rtp::{Assemble, Numbers, Reception, Reorder, Tally, parse};
use tokio::time::Instant;

use super::Shared;

/// What makes the frames of a track, and the rate of its times. `None` for one we do not take.
pub(super) fn assembler(track: &Track) -> Option<(Box<dyn Assemble>, NonZeroU32)> {
    let (codec, rate) = track.supported()?;
    let assembler = bh_rtp::assembler(codec, rate, track.config.clone(), track.header_bits)?;
    Some((assembler, rate))
}

pub(super) struct Delivery {
    assembler: Box<dyn Assemble>,
    rate: NonZeroU32,
    payload_type: u8,
    channel: u8,
    reorder: Reorder,
    reception: Reception,
    pub sink: Arc<dyn Sink>,
    shared: Arc<Shared>,
    /// Frames the sink did not take.
    refused: u64,
    /// How many frames were left out before this start.
    left_out_before: u64,
    /// Set for a stream that may have nothing to say for long, as metadata.
    at_once: Option<Arc<StreamConfig>>,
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
        (assembler, rate): (Box<dyn Assemble>, NonZeroU32),
        track: &Track,
        sink: Arc<dyn Sink>,
        shared: Arc<Shared>,
    ) -> Self {
        let config = track.config.clone();
        let at_once = config.filter(|config| config.codec().kind() == FrameKind::Metadata);
        Self {
            assembler,
            rate,
            payload_type: track.payload_type,
            channel: 0,
            reorder: Reorder::default(),
            reception: Reception::default(),
            sink,
            shared,
            refused: 0,
            left_out_before: 0,
            at_once: at_once.map(Arc::new),
            first: None,
            last_packet: None,
            last_frame: None,
            source: None,
        }
    }

    /// Before each start.
    pub fn restart(&mut self, channel: u8) {
        self.assembler.restart();
        self.reorder = Reorder::default();
        self.reception = Reception::default();
        self.channel = channel;
        self.left_out_before = self.assembler.tally().left_out;
        self.first = self.at_once.clone();
        self.last_packet = None;
    }

    /// The stream began in the middle of a GOP.
    pub fn waits_for_key_frame(&self) -> bool {
        self.first.is_none() && self.assembler.tally().left_out > self.left_out_before
    }

    /// Key frames come, but not how to decode them.
    pub fn is_unreadable(&self) -> bool {
        self.assembler.tally().unreadable
    }

    /// Silence does not mean that something is wrong.
    pub fn may_be_silent(&self) -> bool {
        self.at_once.is_some()
    }

    /// For a report to the camera.
    pub fn numbers(&mut self) -> Option<Numbers> {
        self.reception.numbers()
    }

    /// A packet out of the RTSP connection.
    pub fn packet(&mut self, channel: u8, bytes: &[u8]) {
        if channel == self.channel
            && let Some((_, now)) = self.arrived(bytes)
        {
            self.take(bytes, now);
        }
    }

    /// A packet over UDP, where one may overtake another.
    pub fn datagram(&mut self, bytes: Vec<u8>) {
        if let Some((sequence, _)) = self.arrived(&bytes) {
            self.reorder.put(sequence, bytes, Instant::now().into_std());
            self.take_ordered();
        }
    }

    /// When [`Delivery::settle`] has something to do.
    pub fn due(&self) -> Option<Instant> {
        self.reorder.due().map(Instant::from_std)
    }

    /// Gives up packets that are missing for too long.
    pub fn settle(&mut self) {
        self.reorder.settle(Instant::now().into_std());
        self.take_ordered();
    }

    fn take_ordered(&mut self) {
        // Without a clock after 1970 a frame has no time, and nothing could be recorded.
        let Some(now) = now() else { return };
        while let Some(bytes) = self.reorder.take() {
            self.take(&bytes, now);
        }
    }

    /// Notes a packet of this stream, in the order of arrival.
    fn arrived(&mut self, bytes: &[u8]) -> Option<(u16, UtcMicros)> {
        let packet = parse(bytes).filter(|packet| packet.payload_type == self.payload_type)?;
        let now = now()?;
        self.last_packet = Some(Instant::now());
        self.source = Some(packet.source);
        self.reception.packet(&packet, now, self.rate);
        Some((packet.sequence, now))
    }

    fn take(&mut self, bytes: &[u8], now: UtcMicros) {
        let Some(packet) = parse(bytes) else { return };
        for frame in self.assembler.packet(&packet, now) {
            self.last_frame = Some(now);
            if self.first.is_none() {
                self.first = Some(Arc::clone(frame.config()));
            }
            if self.sink.frame(Arc::new(frame)) == Take::Refused {
                self.refused = self.refused.saturating_add(1);
                self.assembler.need_start();
                break;
            }
            self.shared.frames.fetch_add(1, Ordering::Relaxed);
        }
        let Tally { lost, left_out, .. } = self.assembler.tally();
        let left_out = left_out.saturating_add(self.refused);
        self.shared.lost_packets.store(lost, Ordering::Relaxed);
        self.shared.left_out.store(left_out, Ordering::Relaxed);
    }
}

/// The clock of this computer, the only one that counts.
fn now() -> Option<UtcMicros> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    UtcMicros::new(i64::try_from(since.as_micros()).ok()?).ok()
}
