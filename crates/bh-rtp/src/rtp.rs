//! RTP packets (RFC 3550): their header, the order they come in, and their time.

const VERSION: u8 = 2;
/// A larger step is not a loss: the camera counts anew.
const MAX_GAP: u16 = 3_000;

#[derive(Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    /// The last packet of a picture.
    pub marker: bool,
    pub payload_type: u8,
    pub sequence: u16,
    pub timestamp: u32,
    pub source: u32,
    pub payload: &'a [u8],
}

/// `None` for what is no RTP packet, or a cut one.
pub fn parse(bytes: &[u8]) -> Option<Packet<'_>> {
    let (head, mut payload) = bytes.split_first_chunk::<12>()?;
    let [first, second, s0, s1, t0, t1, t2, t3, c0, c1, c2, c3] = *head;
    if first >> 6 != VERSION {
        return None;
    }
    payload = payload.get(usize::from(first & 0x0f) * 4..)?;
    if first & 0x10 != 0 {
        let ([_, _, high, low], rest) = payload.split_first_chunk::<4>()?;
        payload = rest.get(usize::from(u16::from_be_bytes([*high, *low])) * 4..)?;
    }
    if first & 0x20 != 0 {
        let padding = usize::from(*payload.last()?);
        let end = payload.len().checked_sub(padding)?;
        payload = payload.get(..end).filter(|_| padding > 0)?;
    }
    Some(Packet {
        marker: second & 0x80 != 0,
        payload_type: second & 0x7f,
        sequence: u16::from_be_bytes([s0, s1]),
        timestamp: u32::from_be_bytes([t0, t1, t2, t3]),
        source: u32::from_be_bytes([c0, c1, c2, c3]),
        payload,
    })
}

/// Counts what is missing between packets.
#[derive(Default)]
pub(crate) struct Order {
    expected: Option<u16>,
    /// The number that follows one that did not fit. When it comes, the camera counts anew.
    anew: Option<u16>,
}

impl Order {
    /// How many packets are missing before this one; `None` for one that is late or double and
    /// is left out.
    pub fn missing_before(&mut self, sequence: u16) -> Option<u32> {
        let next = sequence.wrapping_add(1);
        let gap = sequence.wrapping_sub(self.expected.unwrap_or(sequence));
        let missing = if gap < MAX_GAP {
            u32::from(gap)
        } else if self.anew == Some(sequence) {
            // How many is not known: at least the one left out.
            1
        } else {
            self.anew = Some(next);
            return None;
        };
        *self = Self {
            expected: Some(next),
            anew: None,
        };
        Some(missing)
    }
}

/// Joins the 32-bit counter of a stream where it starts over.
#[derive(Default)]
pub(crate) struct Ticks {
    last: Option<(u32, u64)>,
    highest: u64,
}

impl Ticks {
    /// Pictures may be shown in another order than they come, so a step back is allowed.
    pub fn at(&mut self, timestamp: u32) -> u64 {
        let ticks = match self.last {
            Some((before, ticks)) => {
                let step = timestamp.wrapping_sub(before).cast_signed();
                ticks.saturating_add_signed(i64::from(step))
            }
            None => self
                .highest
                .saturating_add(1 << 32)
                .saturating_add(u64::from(timestamp)),
        };
        self.last = Some((timestamp, ticks));
        self.highest = self.highest.max(ticks);
        ticks
    }

    /// The camera may count from anywhere now. What follows is later than all before, by hours.
    pub fn break_off(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_with_everything() {
        let bytes = [
            0b1011_0001,
            0xe0,
            1,
            2,
            0,
            0,
            0,
            9,
            0,
            0,
            0,
            7, // two flags, one source
            1,
            1,
            1,
            1, // that source
            0xab,
            0xac,
            0,
            1,
            5,
            5,
            5,
            5, // extension
            40,
            41,
            0,
            2, // payload and padding
        ];
        let expected = Packet {
            marker: true,
            payload_type: 96,
            sequence: 0x0102,
            timestamp: 9,
            source: 7,
            payload: &[40, 41],
        };
        assert_eq!(parse(&bytes), Some(expected));
        for end in 0..24 {
            assert_eq!(parse(&bytes[..end]), None, "{end}");
        }
    }

    #[test]
    fn wrong_versions_and_lengths_are_refused() {
        let with = |first: u8, rest: &[u8]| {
            let mut bytes = vec![0; 12];
            bytes[0] = first;
            bytes.extend(rest);
            parse(&bytes).is_some()
        };
        assert!(with(0x80, &[]));
        assert!(!with(0x40, &[1]));
        assert!(!with(0x8f, &[0; 59]));
        assert!(!with(0x90, &[0, 0, 0xff, 0xff, 1]));
        assert!(!with(0xa0, &[]));
        assert!(!with(0xa0, &[1, 0]));
        assert!(!with(0xa0, &[1, 3]));
    }

    #[test]
    fn missing_packets_are_counted() {
        let mut order = Order::default();
        let found: Vec<Option<u32>> = [65_534, 65_535, 0, 3, 2, 4]
            .into_iter()
            .map(|sequence| order.missing_before(sequence))
            .collect();
        let expected = [Some(0), Some(0), Some(0), Some(2), None, Some(0)];
        assert_eq!(found, expected);
        // From 4 to 40000: only the second one is believed.
        assert_eq!(order.missing_before(40_000), None);
        assert_eq!(order.missing_before(40_001), Some(1));
        assert_eq!(order.missing_before(40_002), Some(0));
    }

    #[test]
    fn times_go_on_over_the_end_of_the_counter() {
        let mut ticks = Ticks::default();
        let first = ticks.at(u32::MAX - 9);
        assert_eq!(ticks.at(20) - first, 30);
        assert_eq!(first - ticks.at(u32::MAX - 19), 10);
        ticks.break_off();
        assert!(ticks.at(0) > first + 30);
    }
}
