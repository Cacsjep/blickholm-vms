//! How well a stream arrives, as a receiver tells its sender (RFC 3550, 6.4.1 and appendix A).

use std::num::NonZeroU32;

use bh_media::UtcMicros;

use crate::rtp::Packet;

/// A larger step is a camera that counts anew.
const MAX_STEP: u16 = 3_000;
const MAX_LOST: u32 = 0x7f_ffff;

/// The numbers of one report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Numbers {
    /// The number the sender calls the stream by.
    pub source: u32,
    /// Lost since the last report, in 256ths.
    pub fraction: u8,
    /// Lost in all, at most 24 bits.
    pub lost: u32,
    /// The highest number that came, with how often the counter started over above it.
    pub highest: u32,
    /// How unevenly the packets come, in ticks of the stream.
    pub jitter: u32,
}

struct Seen {
    source: u32,
    first: u32,
    highest: u32,
    received: u32,
    /// Expected and received at the last report.
    reported: (u32, u32),
    /// The distance between arrival and the stream's own time, for the last packet.
    transit: u32,
    /// 16 times what is reported.
    jitter: u64,
}

#[derive(Default)]
pub struct Reception(Option<Seen>);

impl Reception {
    /// Every packet, also a late one, in the order of arrival.
    pub fn packet(&mut self, packet: &Packet<'_>, arrival: UtcMicros, rate: NonZeroU32) {
        let micros = u128::from(arrival.get().unsigned_abs());
        let ticks = micros * u128::from(rate.get()) / 1_000_000;
        // Only distances count, so the upper bits may go.
        let ticks = u32::try_from(ticks & u128::from(u32::MAX)).unwrap_or_default();
        let transit = ticks.wrapping_sub(packet.timestamp);
        if let Some(seen) = &mut self.0
            && seen.source == packet.source
        {
            // The lower 16 bits of the highest one.
            let [_, _, high, low] = seen.highest.to_be_bytes();
            let step = packet
                .sequence
                .wrapping_sub(u16::from_be_bytes([high, low]));
            if !(MAX_STEP..=u16::MAX - MAX_STEP).contains(&step) {
                if step < MAX_STEP {
                    seen.highest = seen.highest.wrapping_add(step.into());
                }
                seen.received = seen.received.wrapping_add(1);
                let change = transit.wrapping_sub(seen.transit).cast_signed();
                seen.transit = transit;
                let faded = (seen.jitter + 8) >> 4;
                seen.jitter = seen.jitter + u64::from(change.unsigned_abs()) - faded;
                return;
            }
        }
        self.0 = Some(Seen {
            source: packet.source,
            first: packet.sequence.into(),
            highest: packet.sequence.into(),
            received: 1,
            reported: (0, 0),
            transit,
            jitter: 0,
        });
    }

    /// The numbers for a report now. `None` before the first packet.
    pub fn numbers(&mut self) -> Option<Numbers> {
        let seen = self.0.as_mut()?;
        let expected = seen.highest.wrapping_sub(seen.first).wrapping_add(1);
        let now = expected.wrapping_sub(seen.reported.0);
        let came = seen.received.wrapping_sub(seen.reported.1);
        seen.reported = (expected, seen.received);
        let missing = u64::from(now.saturating_sub(came)) * 256;
        let fraction = missing.checked_div(now.into()).unwrap_or(0).min(255);
        Some(Numbers {
            source: seen.source,
            fraction: u8::try_from(fraction).unwrap_or(u8::MAX),
            lost: expected.saturating_sub(seen.received).min(MAX_LOST),
            highest: seen.highest,
            jitter: u32::try_from(seen.jitter >> 4).unwrap_or(u32::MAX),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse, testing::rtp};

    fn feed(reception: &mut Reception, sequence: u16, timestamp: u32, micros: i64) {
        let bytes = rtp(sequence, timestamp, false, &[1]);
        let arrival = UtcMicros::new(micros).unwrap();
        let rate = NonZeroU32::new(1_000_000).unwrap();
        reception.packet(&parse(&bytes).unwrap(), arrival, rate);
    }

    #[test]
    fn losses_are_reported_once_and_in_all() {
        let mut reception = Reception::default();
        assert_eq!(reception.numbers(), None);
        // Four of five come, over the end of the counter.
        for sequence in [65_534, 0, 2] {
            feed(&mut reception, sequence, 0, 0);
        }
        feed(&mut reception, 1, 0, 0);
        let numbers = reception.numbers().unwrap();
        assert_eq!((numbers.source, numbers.lost), (7, 1));
        assert_eq!((numbers.highest, numbers.fraction), (65_538, 51));
        assert_eq!(numbers.jitter, 0);
        feed(&mut reception, 3, 0, 0);
        let next = reception.numbers().unwrap();
        assert_eq!((next.lost, next.fraction), (1, 0));
        feed(&mut reception, 30_000, 0, 0);
        assert_eq!(reception.numbers().unwrap().lost, 0);
    }

    #[test]
    fn packets_that_come_unevenly_are_seen() {
        let mut reception = Reception::default();
        for number in 0..200_u16 {
            // Every second one is 100 ticks late.
            let sent = u32::from(number) * 1_000;
            let late = i64::from(number % 2) * 100;
            feed(&mut reception, number, sent, i64::from(sent) + late);
        }
        let jitter = reception.numbers().unwrap().jitter;
        assert!((95..=100).contains(&jitter), "{jitter}");
    }
}
