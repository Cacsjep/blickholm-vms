//! What the rules want of a stream, and for how long it goes on being written.

use std::time::Duration;

use bh_model::id::RuleId;
use bh_model::rule::{BeforeFrom, Rule, Wanted, While, Writing};
use tokio::time::Instant;

use crate::motion::Motion;

/// What is written, and until when it goes on after the reason ended.
pub(crate) struct Kept {
    pub writing: Writing,
    pub until: Option<Instant>,
}

impl Kept {
    /// `None` for what no rule records any more, and after the seconds after.
    pub fn next(known: Option<Self>, want: Option<&Wanted>, now: Instant) -> Option<Self> {
        let want = want?;
        if let Some(writing) = &want.now {
            return Some(Self {
                writing: writing.clone(),
                until: None,
            });
        }
        let known = known?;
        let after = Duration::from_secs(u64::from(known.writing.after.get()));
        let until = known.until.unwrap_or(now + after);
        (until > now).then_some(Self {
            until: Some(until),
            ..known
        })
    }
}

/// The first of two moments, as far as there are any.
pub(crate) fn earlier(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    [a, b].into_iter().flatten().min()
}

/// The first arrival that is recorded: from the seconds before the motion on, or from now for a
/// rule that always lasts.
pub(crate) fn begins_at(motion: Motion, before: u8) -> i64 {
    let since = if motion.is_on { motion.since } else { None };
    since.map_or(i64::MAX, |since| {
        since.get().saturating_sub(i64::from(before) * 1_000_000)
    })
}

/// Because of which of the rules the seconds before are held.
pub(crate) fn rules_before<'a>(
    rules: impl Iterator<Item = &'a Rule>,
) -> impl Iterator<Item = RuleId> {
    rules
        .filter(|rule| rule.lasts == While::Motion && rule.record.before.get() > 0)
        .map(|rule| rule.id.clone())
}

/// None when the rule saves the bandwidth: then this stream begins with the motion.
pub(crate) fn seconds_before(want: &Wanted) -> u8 {
    match want.before_from {
        BeforeFrom::SameStream => want.before.get(),
        BeforeFrom::Small => 0,
    }
}

/// What two entries want of one stream, when the camera has only one for the large and the small.
pub(crate) fn joined(a: Wanted, b: Wanted) -> Wanted {
    let is_same = a.before_from == BeforeFrom::SameStream || b.before_from == a.before_from;
    Wanted {
        stream: a.stream,
        before: a.before.max(b.before),
        before_from: if is_same {
            a.before_from
        } else {
            b.before_from
        },
        now: match (a.now, b.now) {
            (Some(a), Some(b)) => Some(Writing {
                after: a.after.max(b.after),
                storage: if a.storage.is_some() && a.days >= b.days {
                    a.storage
                } else {
                    b.storage.or(a.storage)
                },
                days: a.days.max(b.days),
                or_storage_days: a.or_storage_days || b.or_storage_days,
                sound: a.sound || b.sound,
                metadata: a.metadata || b.metadata,
                rules: a.rules.into_iter().chain(b.rules).collect(),
            }),
            (a, b) => a.or(b),
        },
    }
}
