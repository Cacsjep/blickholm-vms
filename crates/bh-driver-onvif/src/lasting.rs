//! Makes one start and one end of what several rules or topics of a camera report at a time, and
//! ends what a camera no longer names after its events had to be asked for anew.

use std::collections::{HashMap, HashSet};

use bh_driver::{DeviceEvent, EventKind, EventState};

/// A camera has fewer parts, kinds and rules. What comes beyond it is left out.
const MAX_KNOWN: usize = 4096;

#[derive(Debug, Default)]
struct Causes {
    active: HashSet<String>,
    /// Active before the events were lost, and not named again since.
    unseen: HashSet<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Lasting(HashMap<(String, EventKind), Causes>);

impl Lasting {
    /// What to hand on: a start with the first cause, an end with the last. The first word on a
    /// part is always handed on, because it says how things stand.
    pub fn take(&mut self, event: DeviceEvent, cause: String) -> Option<DeviceEvent> {
        let key = (event.part.clone(), event.kind.clone());
        let is_first = !self.0.contains_key(&key);
        if is_first && self.0.len() >= MAX_KNOWN {
            return None;
        }
        let causes = self.0.entry(key).or_default();
        causes.unseen.remove(&cause);
        let was_active = !causes.active.is_empty();
        match event.state {
            EventState::Start if causes.active.len() < MAX_KNOWN => {
                causes.active.insert(cause);
            }
            EventState::Start => {}
            EventState::End => {
                causes.active.remove(&cause);
            }
        }
        let is_active = !causes.active.is_empty();
        (is_first || was_active != is_active).then_some(event)
    }

    /// The events are asked for anew: the camera now says again what is active.
    pub fn begin_again(&mut self) {
        for causes in self.0.values_mut() {
            causes.unseen.clone_from(&causes.active);
        }
    }

    /// The camera has said how things stand. What it did not name again has ended unseen.
    pub fn settle(&mut self) -> Vec<DeviceEvent> {
        let mut ended = Vec::new();
        for ((part, kind), causes) in &mut self.0 {
            if causes.unseen.is_empty() {
                continue;
            }
            for cause in causes.unseen.drain() {
                causes.active.remove(&cause);
            }
            if causes.active.is_empty() {
                ended.push(DeviceEvent {
                    part: part.clone(),
                    kind: kind.clone(),
                    state: EventState::End,
                    present: true,
                });
            }
        }
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(state: EventState) -> DeviceEvent {
        DeviceEvent {
            part: "sensor:0".to_owned(),
            kind: EventKind::Motion,
            state,
            present: false,
        }
    }

    fn states(lasting: &mut Lasting, steps: &[(EventState, &str)]) -> Vec<Option<EventState>> {
        let mut take = |(state, cause): &(EventState, &str)| {
            let taken = lasting.take(event(*state), (*cause).to_owned());
            taken.map(|event| event.state)
        };
        steps.iter().map(&mut take).collect()
    }

    #[test]
    fn motion_lasts_while_one_rule_reports_it() {
        use EventState::{End, Start};
        let steps = [
            (End, "a"),
            (End, "b"),
            (Start, "a"),
            (Start, "b"),
            (Start, "b"),
            (End, "a"),
            (End, "b"),
            (Start, "b"),
        ];
        assert_eq!(
            states(&mut Lasting::default(), &steps),
            [
                Some(End),
                None,
                Some(Start),
                None,
                None,
                None,
                Some(End),
                Some(Start)
            ]
        );
    }

    #[test]
    fn what_ended_while_nobody_listened_ends_afterwards() {
        use EventState::Start;
        let mut lasting = Lasting::default();
        states(&mut lasting, &[(Start, "a"), (Start, "b")]);
        assert_eq!(lasting.settle(), []);
        lasting.begin_again();
        assert_eq!(states(&mut lasting, &[(Start, "a")]), [None]);
        assert_eq!(lasting.settle(), []);
        lasting.begin_again();
        let ended = lasting.settle();
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].state, EventState::End);
        assert_eq!(lasting.settle(), []);
    }
}
