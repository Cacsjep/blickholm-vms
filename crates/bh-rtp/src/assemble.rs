//! Makes whole pictures of the packets of H.264 and H.265.

#[cfg(test)]
mod tests;

use std::num::NonZeroU32;
use std::sync::Arc;

use bh_media::{Codec, Frame, MediaTime, StartPoint, StreamConfig, UtcMicros, units};

use crate::rtp::{Order, Packet, Ticks};
use crate::units::{Builder, Kind, SetKind, Sets, kind};
use crate::{Assemble, Tally, h264, h265};

/// The picture whose packets are coming.
struct Open {
    timestamp: u32,
    arrival: UtcMicros,
    /// Packets are missing right before it, perhaps its own first ones.
    after_loss: bool,
}

/// The units of a picture by what they are.
struct Sorted<'a> {
    sets: Vec<(SetKind, &'a [u8])>,
    rest: Vec<&'a [u8]>,
    /// Of the first slice; `None` without any.
    slice: Option<(StartPoint, bool)>,
}

pub(crate) struct Assembler {
    codec: Codec,
    rate: NonZeroU32,
    sets: Sets,
    config: Option<Arc<StreamConfig>>,
    source: Option<u32>,
    order: Order,
    ticks: Ticks,
    open: Option<Open>,
    builder: Builder,
    lost: u32,
    needs_key_frame: bool,
    /// All packets that were missing, since the beginning.
    pub lost_ever: u64,
    /// Whole pictures not given out because a key frame has to come first.
    pub left_out: u64,
    /// A key frame came, but its parameter sets do not say how to decode it.
    pub unreadable: bool,
}

impl Assembler {
    /// `config` as the camera described it, if it did.
    pub fn new(codec: Codec, rate: NonZeroU32, config: Option<StreamConfig>) -> Self {
        Self {
            codec,
            rate,
            sets: config.as_ref().map(Sets::of).unwrap_or_default(),
            config: config.map(Arc::new),
            source: None,
            order: Order::default(),
            ticks: Ticks::default(),
            open: None,
            builder: Builder::default(),
            lost: 0,
            needs_key_frame: true,
            lost_ever: 0,
            left_out: 0,
            unreadable: false,
        }
    }

    /// The stream begins anew, after a pause or because the camera counts anew.
    pub fn restart(&mut self) {
        self.order = Order::default();
        self.ticks.break_off();
        self.open = None;
        self.builder = Builder::default();
        self.lost = 0;
        self.needs_key_frame = true;
        self.unreadable = false;
    }

    /// The next frame given out is a key frame.
    pub fn need_key_frame(&mut self) {
        self.needs_key_frame = true;
    }

    /// The frames that are whole with this packet: two when it ends one and is another.
    pub fn packet(&mut self, packet: &Packet<'_>, arrival: UtcMicros) -> Vec<Frame> {
        if self.source.replace(packet.source) != Some(packet.source) {
            self.restart();
        }
        let Some(missing) = self.order.missing_before(packet.sequence) else {
            return Vec::new();
        };
        if missing > 0 {
            self.lost = self.lost.saturating_add(missing);
            self.lost_ever = self.lost_ever.saturating_add(missing.into());
            // The picture under way is not whole. Whether another one began is not known.
            self.open = None;
            self.builder = Builder::default();
        }
        let mut frames = Vec::new();
        if let Some(open) = &self.open
            && open.timestamp != packet.timestamp
        {
            frames.extend(self.finish(false));
        }
        self.open.get_or_insert(Open {
            timestamp: packet.timestamp,
            arrival,
            after_loss: missing > 0,
        });
        match self.codec {
            Codec::H265 => h265::unpack(packet.payload, &mut self.builder),
            _ => h264::unpack(packet.payload, &mut self.builder),
        }
        if packet.marker {
            frames.extend(self.finish(true));
        }
        frames
    }

    /// `by_marker`: the camera says that the picture ends here. Some say it after each parameter
    /// set, too; then the picture goes on.
    fn finish(&mut self, by_marker: bool) -> Option<Frame> {
        let open = self.open.take()?;
        let builder = std::mem::take(&mut self.builder);
        let Some(sorted) = builder.bytes().and_then(|bytes| sort(self.codec, bytes)) else {
            self.lost = self.lost.saturating_add(1);
            return None;
        };
        if by_marker && sorted.slice.is_none() {
            self.open = Some(open);
            self.builder = builder;
            return None;
        }
        if self.sets.learn(&sorted.sets) {
            self.config = self.sets.config(self.codec).map(Arc::new);
        }
        let (start, first) = sorted.slice?;
        if open.after_loss && !first {
            self.lost = self.lost.saturating_add(1);
            return None;
        }
        if self.needs_key_frame && start == StartPoint::No {
            self.left_out = self.left_out.saturating_add(1);
            return None;
        }
        let Some(config) = &self.config else {
            self.unreadable = true;
            return None;
        };
        // The parameter sets go with the configuration, not with the frame.
        let mut payload = if sorted.sets.is_empty() {
            builder.into_bytes()
        } else {
            row(&sorted.rest)
        };
        // A frame may be kept for long, and with it whatever its buffer has too much.
        payload.shrink_to_fit();
        let time = MediaTime {
            ticks: self.ticks.at(open.timestamp),
            rate: self.rate,
        };
        let config = Arc::clone(config);
        let frame = Frame::new(config, start, time, open.arrival, self.lost, payload).ok()?;
        self.lost = 0;
        self.needs_key_frame = false;
        Some(frame)
    }
}

impl Assemble for Assembler {
    fn packet(&mut self, packet: &Packet<'_>, arrival: UtcMicros) -> Vec<Frame> {
        Self::packet(self, packet, arrival)
    }

    fn restart(&mut self) {
        Self::restart(self);
    }

    fn need_start(&mut self) {
        self.need_key_frame();
    }

    fn tally(&self) -> Tally {
        Tally {
            lost: self.lost_ever,
            left_out: self.left_out,
            unreadable: self.unreadable,
        }
    }
}

fn sort(codec: Codec, bytes: &[u8]) -> Option<Sorted<'_>> {
    let mut sorted = Sorted {
        sets: Vec::new(),
        rest: Vec::new(),
        slice: None,
    };
    for unit in units(bytes).ok()? {
        match kind(codec, unit) {
            Kind::Set(which) => sorted.sets.push((which, unit)),
            Kind::Slice { start, first } => {
                sorted.slice.get_or_insert((start, first));
                sorted.rest.push(unit);
            }
            Kind::Other => sorted.rest.push(unit),
        }
    }
    Some(sorted)
}

fn row(units: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(units.iter().map(|unit| unit.len() + 4).sum());
    for unit in units {
        // Each was read from a row, so its length fits.
        bytes.extend(u32::try_from(unit.len()).unwrap_or(u32::MAX).to_be_bytes());
        bytes.extend(*unit);
    }
    bytes
}
