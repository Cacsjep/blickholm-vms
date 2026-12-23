//! How long somebody who failed to sign in has to wait before the next attempt: a plain table that
//! is told the time.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::time::{Duration, Instant};

/// Whoever fails chooses the name, so only its beginning is kept.
const MAX_NAME_CHARS: usize = 100;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// From this failure on there is a wait.
    pub failures: u32,
    /// It doubles with every further failure.
    pub first_wait: Duration,
    pub longest_wait: Duration,
    /// After this time without a failure the earlier ones no longer count.
    pub forget_after: Duration,
    pub max_entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            failures: 5,
            first_wait: Duration::from_secs(2),
            longest_wait: Duration::from_secs(5 * 60),
            forget_after: Duration::from_secs(15 * 60),
            max_entries: 10_000,
        }
    }
}

impl Limits {
    fn wait(&self, count: u32) -> Duration {
        match count.checked_sub(self.failures) {
            None => Duration::ZERO,
            Some(more) => self
                .first_wait
                .saturating_mul(2_u32.saturating_pow(more))
                .min(self.longest_wait),
        }
    }
}

/// What failures are counted for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Name(String),
    /// `None` is a caller on this computer.
    Address(Option<IpAddr>),
}

impl Key {
    pub(super) fn name(name: &str) -> Self {
        let lower = name.chars().flat_map(char::to_lowercase);
        Self::Name(lower.take(MAX_NAME_CHARS).collect())
    }

    /// Whoever has one IPv6 address has the 2^64 beside it too, so they count as one.
    pub(super) fn address(from: Option<IpAddr>) -> Self {
        Self::Address(from.map(|address| match address {
            IpAddr::V4(_) => address,
            IpAddr::V6(long) => IpAddr::V6(Ipv6Addr::from(u128::from(long) & (u128::MAX << 64))),
        }))
    }
}

struct Entry {
    count: u32,
    last: Instant,
    /// Before this there is no further attempt.
    until: Instant,
}

/// An attempt counts as a failure from its beginning, so that many at the same time cannot all
/// pass before the first of them has failed. One that did not fail is taken back.
pub(super) struct Failures {
    limits: Limits,
    entries: HashMap<Key, Entry>,
}

impl Failures {
    pub(super) fn new(limits: Limits) -> Self {
        Self {
            limits,
            entries: HashMap::new(),
        }
    }

    /// Counts an attempt, or says how long to wait, which does not count.
    pub(super) fn begin(&mut self, keys: &[Key], now: Instant) -> Result<(), Duration> {
        let wait = keys
            .iter()
            .filter_map(|key| self.entries.get(key))
            .map(|entry| entry.until.saturating_duration_since(now))
            .max()
            .unwrap_or_default();
        if !wait.is_zero() {
            return Err(wait);
        }
        for key in keys {
            self.count(key, now);
        }
        Ok(())
    }

    /// The attempt has failed. The wait begins now, however long the attempt took.
    pub(super) fn failed(&mut self, keys: &[Key], now: Instant) {
        for key in keys {
            if let Some(entry) = self.entries.get_mut(key) {
                entry.last = now;
                entry.until = now + self.limits.wait(entry.count);
            }
        }
    }

    /// The attempt was not decided, or it was right: it was no failure.
    pub(super) fn take_back(&mut self, key: &Key, now: Instant) {
        if let Some(entry) = self.entries.get_mut(key) {
            entry.count = entry.count.saturating_sub(1);
            entry.until = now;
            if entry.count == 0 {
                self.entries.remove(key);
            }
        }
    }

    pub(super) fn forget(&mut self, key: &Key) {
        self.entries.remove(key);
    }

    fn count(&mut self, key: &Key, now: Instant) {
        let forget_after = self.limits.forget_after;
        let before = self
            .entries
            .get(key)
            .filter(|entry| !entry.is_over(forget_after, now))
            .map_or(0, |entry| entry.count);
        if !self.entries.contains_key(key) {
            self.make_room(now);
        }
        let count = before.saturating_add(1);
        let entry = Entry {
            count,
            last: now,
            until: now + self.limits.wait(count),
        };
        self.entries.insert(key.clone(), entry);
    }

    fn make_room(&mut self, now: Instant) {
        if self.entries.len() < self.limits.max_entries {
            return;
        }
        let forget_after = self.limits.forget_after;
        self.entries
            .retain(|_, entry| !entry.is_over(forget_after, now));
        if self.entries.len() < self.limits.max_entries {
            return;
        }
        let oldest = self.entries.iter().min_by_key(|(_, entry)| entry.last);
        if let Some(key) = oldest.map(|(key, _)| key.clone()) {
            self.entries.remove(&key);
        }
    }
}

impl Entry {
    fn is_over(&self, forget_after: Duration, now: Instant) -> bool {
        now.saturating_duration_since(self.last) >= forget_after
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn table() -> Failures {
        Failures::new(Limits::default())
    }

    /// One attempt that fails at once.
    fn fail(table: &mut Failures, keys: &[Key], now: Instant) -> Result<(), Duration> {
        table.begin(keys, now)?;
        table.failed(keys, now);
        Ok(())
    }

    #[test]
    fn the_wait_begins_with_the_fifth_failure_and_doubles_to_five_minutes() {
        let limits = Limits::default();
        let seconds: Vec<u64> = (3..14).map(|count| limits.wait(count).as_secs()).collect();
        assert_eq!(seconds, [0, 0, 2, 4, 8, 16, 32, 64, 128, 256, 300]);
        assert_eq!(limits.wait(u32::MAX), limits.longest_wait);
    }

    #[test]
    fn who_waits_is_told_how_long_and_asking_does_not_make_it_longer() {
        let (mut table, keys, now) = (table(), [Key::name("ann")], Instant::now());
        for _ in 0..5 {
            assert_eq!(fail(&mut table, &keys, now), Ok(()));
        }
        assert_eq!(table.begin(&keys, now), Err(2 * SECOND));
        assert_eq!(table.begin(&keys, now + SECOND), Err(SECOND));
        let later = now + 2 * SECOND;
        assert_eq!(fail(&mut table, &keys, later), Ok(()));
        assert_eq!(table.begin(&keys, later), Err(4 * SECOND));
    }

    #[test]
    fn the_wait_counts_from_the_end_of_the_attempt() {
        let (mut table, keys, now) = (table(), [Key::name("ann")], Instant::now());
        for _ in 0..4 {
            fail(&mut table, &keys, now).unwrap();
        }
        table.begin(&keys, now).unwrap();
        table.failed(&keys, now + 3 * SECOND);
        assert_eq!(table.begin(&keys, now + 3 * SECOND), Err(2 * SECOND));
    }

    #[test]
    fn attempts_at_the_same_time_do_not_get_around_it() {
        let (mut table, keys, now) = (table(), [Key::name("ann")], Instant::now());
        let passed = (0..20).filter(|_| table.begin(&keys, now).is_ok()).count();
        assert_eq!(passed, 5);
    }

    #[test]
    fn name_and_address_count_apart() {
        let (mut table, now) = (table(), Instant::now());
        let from = |last| Key::address(Some(IpAddr::from([192, 0, 2, last])));
        for number in 0..5 {
            let keys = [Key::name(&format!("user{number}")), from(1)];
            fail(&mut table, &keys, now).unwrap();
        }
        assert!(table.begin(&[Key::name("other"), from(1)], now).is_err());
        assert!(table.begin(&[Key::name("user1"), from(2)], now).is_ok());
    }

    #[test]
    fn a_right_attempt_is_no_failure() {
        let (mut table, now) = (table(), Instant::now());
        let (name, address) = (Key::name("ann"), Key::address(None));
        let keys = [name.clone(), address.clone()];
        for _ in 0..4 {
            fail(&mut table, &keys, now).unwrap();
        }
        table.begin(&keys, now).unwrap();
        table.forget(&name);
        table.take_back(&address, now);
        assert!(!table.entries.contains_key(&name));
        assert_eq!(table.entries[&address].count, 4);
        assert_eq!(table.begin(&keys, now), Ok(()));
    }

    #[test]
    fn failures_are_forgotten_after_a_quiet_time() {
        let (mut table, keys, now) = (table(), [Key::name("ann")], Instant::now());
        for _ in 0..5 {
            fail(&mut table, &keys, now).unwrap();
        }
        let later = now + Limits::default().forget_after;
        table.begin(&keys, later).unwrap();
        assert_eq!(table.entries[&keys[0]].count, 1);
    }

    #[test]
    fn the_table_has_an_upper_end_and_the_oldest_goes() {
        let mut table = Failures::new(Limits {
            max_entries: 3,
            ..Limits::default()
        });
        let now = Instant::now();
        for (number, name) in (0_u32..).zip(["a", "b", "c", "d"]) {
            fail(&mut table, &[Key::name(name)], now + number * SECOND).unwrap();
        }
        assert_eq!(table.entries.len(), 3);
        assert!(!table.entries.contains_key(&Key::name("a")));
        assert!(table.entries.contains_key(&Key::name("d")));
    }

    #[test]
    fn keys_ignore_case_length_and_the_second_half_of_a_long_address() {
        assert_eq!(Key::name("Ann"), Key::name("aNN"));
        let Key::Name(kept) = Key::name(&"x".repeat(5000)) else {
            panic!("not a name");
        };
        assert_eq!(kept.len(), MAX_NAME_CHARS);
        let long = |text: &str| Key::address(Some(text.parse().unwrap()));
        assert_eq!(long("2001:db8::1"), long("2001:db8::2:1"));
        assert_ne!(long("2001:db8::1"), long("2001:db8:0:1::1"));
    }
}
