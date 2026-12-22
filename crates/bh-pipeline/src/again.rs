//! When a stream that failed is tried again.

use std::time::Duration;

use bh_driver::{Again, Fault};
use tokio::time::Instant;

const SLOW: Duration = Duration::from_secs(300);
const LOCKED: Duration = Duration::from_secs(30 * 60);
/// After running for so long the pauses begin small again.
const PROVEN: Duration = Duration::from_secs(60);
/// Ready sessions lost in this time, until none is kept.
const READY_LOST: usize = 3;
const READY_LOST_IN: Duration = Duration::from_secs(600);

#[derive(Default)]
pub(crate) struct Tries {
    /// Failures since it last ran well.
    count: u32,
    /// Tries with another way of transport.
    turned: usize,
    lost: Vec<Instant>,
    /// The device keeps no ready session: one is made only when the stream is needed.
    pub is_cold: bool,
    /// Makes the pauses of the streams differ, so that not all come back in the same moment.
    spread: u32,
}

/// What to do after a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Next {
    /// `None`: waiting does not help, only a change or a person who asks.
    pub after: Option<Duration>,
    /// Begin with the next way of transport.
    pub turn: bool,
}

impl Tries {
    pub fn new(stream: &str) -> Self {
        let spread = stream
            .bytes()
            .fold(7_u32, |sum, byte| (sum * 31 + u32::from(byte)) % 1_000);
        Self {
            spread,
            ..Self::default()
        }
    }

    /// `ran` is how long frames came before, `ways` the number of transports.
    pub fn next(&mut self, fault: &Fault, ran: Duration, ways: usize, now: Instant) -> Next {
        if ran >= PROVEN {
            self.count = 0;
            self.turned = 0;
        }
        let count = self.count;
        self.count = count.saturating_add(1);
        let mut turn = false;
        let after = match fault.again() {
            _ if is_final(fault) => None,
            Again::Quick | Again::KeyFrameThenQuick | Again::StaysConnected => {
                Some(self.quick(count))
            }
            Again::QuickThenSlow if count < 5 => Some(self.quick(count)),
            Again::QuickThenSlow | Again::Slow => Some(SLOW),
            Again::No => None,
            Again::Careful => Some(match count {
                0 => Duration::from_secs(60),
                1 => Duration::from_secs(600),
                _ => LOCKED,
            }),
            Again::AfterLock => Some(match fault {
                Fault::AuthLocked {
                    minutes: Some(minutes),
                    ..
                } => Duration::from_secs(u64::from(*minutes).saturating_mul(60)),
                _ => LOCKED,
            }),
            Again::AtOnceThenCold => {
                self.lost
                    .retain(|at| now.saturating_duration_since(*at) < READY_LOST_IN);
                self.lost.push(now);
                self.is_cold |= self.lost.len() >= READY_LOST;
                Some(Duration::ZERO)
            }
            Again::WhenSessionFree => {
                self.is_cold = true;
                Some(self.quick(count))
            }
            Again::NextTransport => {
                turn = true;
                self.turned = self.turned.saturating_add(1);
                Some(if self.turned < ways {
                    Duration::ZERO
                } else {
                    self.quick(count)
                })
            }
        };
        Next { after, turn }
    }

    /// 1, 2, 5, 10, then 30 seconds, and up to a fifth more.
    fn quick(&self, count: u32) -> Duration {
        let seconds = match count {
            0 => 1,
            1 => 2,
            2 => 5,
            3 => 10,
            _ => 30,
        };
        let part = count.wrapping_mul(367).wrapping_add(self.spread) % 200;
        Duration::from_millis(seconds * (1_000 + u64::from(part)))
    }
}

/// A stream that is set up in a way we cannot play stays so until somebody changes it. For the
/// device as a whole it is another matter, so the driver itself says "slow". Other faults of that
/// kind can heal in the device without a change here.
fn is_final(fault: &Fault) -> bool {
    matches!(fault, Fault::StreamCodecUnsupported { .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Duration = Duration::ZERO;

    fn seconds(next: Next) -> Option<u64> {
        next.after.map(|after| after.as_secs())
    }

    #[tokio::test(start_paused = true)]
    async fn the_pauses_grow_until_it_ran_well() {
        let mut tries = Tries::new("a");
        let lost = Fault::NetUnreachable;
        let mut next = |ran| seconds(tries.next(&lost, ran, 1, Instant::now())).unwrap();
        for expected in [1..=1, 2..=2, 5..=6, 10..=12, 30..=36, 30..=36] {
            let found = next(NONE);
            assert!(expected.contains(&found), "{found}");
        }
        assert_eq!(next(PROVEN), 1);
        assert_eq!(next(NONE), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_wrong_password_is_not_tried_often() {
        let mut tries = Tries::new("a");
        let wrong = Fault::AuthWrongPassword { user: "vms".into() };
        for expected in [60, 600, 1_800, 1_800] {
            let next = tries.next(&wrong, NONE, 1, Instant::now());
            assert_eq!(seconds(next), Some(expected));
        }
        let next = tries.next(&Fault::AuthMissing, NONE, 1, Instant::now());
        assert_eq!(next.after, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_drops_ready_sessions_gets_none() {
        let mut tries = Tries::new("a");
        let lost = Fault::StreamReadyLost {
            stream: "large".into(),
            seconds: 9,
            reason: None,
            start: None,
        };
        for is_cold in [false, false, true] {
            let next = tries.next(&lost, NONE, 1, Instant::now());
            assert_eq!((next.after, tries.is_cold), (Some(NONE), is_cold));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn every_transport_is_tried_once_before_a_pause() {
        let mut tries = Tries::new("a");
        let blocked = Fault::StreamUdpBlocked { ports: vec![] };
        for waits in [false, true, true] {
            let next = tries.next(&blocked, NONE, 2, Instant::now());
            assert!(next.turn);
            assert_eq!(next.after > Some(NONE), waits);
        }
    }
}
