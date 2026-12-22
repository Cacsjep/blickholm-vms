//! How the things of a recording server are, as it last reported, ready for a row of the page.

use std::collections::HashMap;

use bh_db::Db;
use bh_model::change::AppliedState;
use bh_model::device::{Device, Sensor};
use bh_model::error::ApiError;
use bh_model::id::{Kind, ServerId};
use bh_model::text::Word;
use serde::Serialize;

use crate::query_error;
use crate::world::Part;

/// The later ones are more urgent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum State {
    /// Somebody switched it off.
    Off,
    Applied,
    /// The recording server has not said anything about it yet.
    Waiting,
    Applying {
        step: Word,
    },
    Failed {
        step: Option<Word>,
        error: ApiError,
    },
}

impl State {
    fn urgency(&self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Applied => 1,
            Self::Waiting => 2,
            Self::Applying { .. } => 3,
            Self::Failed { .. } => 4,
        }
    }
}

pub(crate) struct States(HashMap<(Kind, String), AppliedState>);

impl States {
    pub(crate) async fn read(db: &Db, server: &ServerId) -> Result<Self, ApiError> {
        let all = db.applied(server).await.map_err(|why| query_error(&why))?;
        let all = all.into_iter();
        Ok(Self(
            all.map(|one| ((one.kind, one.id), one.state)).collect(),
        ))
    }

    pub(crate) fn of(&self, kind: Kind, id: &str) -> State {
        match self.0.get(&(kind, id.to_owned())) {
            None => State::Waiting,
            Some(AppliedState::Applied) => State::Applied,
            Some(AppliedState::Applying { step }) => State::Applying { step: step.clone() },
            Some(AppliedState::Failed { step, error }) => State::Failed {
                step: step.clone(),
                error: error.clone(),
            },
        }
    }

    /// The most urgent of the camera and its streams.
    pub(crate) fn sensor(&self, part: &Part, sensor: &Sensor) -> State {
        if !sensor.is_on {
            return State::Off;
        }
        let streams = part.streams_of(sensor);
        let below = streams
            .iter()
            .map(|one| self.of(Kind::Stream, one.id.as_str()));
        worst(self.of(Kind::Sensor, sensor.id.as_str()), below)
    }

    /// The most urgent of the device and everything below it.
    pub(crate) fn device(&self, part: &Part, device: &Device) -> State {
        if !device.is_on {
            return State::Off;
        }
        let sensors = part.sensors_of(device).into_iter();
        let below = sensors.map(|sensor| self.sensor(part, sensor));
        worst(self.of(Kind::Device, device.id.as_str()), below)
    }
}

/// The first of several that are equally urgent.
fn worst(own: State, below: impl Iterator<Item = State>) -> State {
    below.fold(own, |worst, one| {
        if one.urgency() > worst.urgency() {
            one
        } else {
            worst
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_branch_shows_what_is_most_urgent_below_it() {
        let failed = |code| State::Failed {
            step: None,
            error: ApiError::new(code, "No."),
        };
        let below = [State::Off, failed("a.b"), State::Waiting, failed("a.c")];
        assert_eq!(worst(State::Applied, below.into_iter()), failed("a.b"));
        assert_eq!(
            worst(State::Applied, [State::Off].into_iter()),
            State::Applied
        );
        assert_eq!(
            serde_json::to_value(failed("a.b")).unwrap(),
            serde_json::json!({
                "state": "failed", "step": null, "error": { "code": "a.b", "error": "No." }
            })
        );
    }
}
