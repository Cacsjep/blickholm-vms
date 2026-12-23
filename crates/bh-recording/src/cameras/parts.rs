//! Sound and metadata of a camera, recorded beside its video when a rule wants them: what goes to
//! the pipeline, and what a person is told when the camera does not give one. The video works all
//! the same then, so that is a notice and no fault of the camera.

use bh_cameras::sessions::Sessions;
use bh_cameras::wishes::of_stream;
use bh_model::device::Sensor;
use bh_model::error::ApiError;
use bh_model::id::DeviceId;
use bh_model::rule::{Rule, beside};
use bh_model::stream::Stream;
use bh_pipeline::PartSetup;

use crate::config::World;

pub(super) fn setups(rules: &[Rule], sensor: &Sensor, streams: &[Stream]) -> Vec<PartSetup> {
    let needed = needed(rules, sensor, streams);
    let setup = |stream: &Stream| PartSetup {
        id: stream.id.clone(),
        key: stream.key.as_str().to_owned(),
        kind: stream.kind,
    };
    needed.map(setup).collect()
}

/// One for each part that a rule needs and the camera refused when it was asked last.
pub(super) fn notices(world: &World, device: &DeviceId, sessions: &Sessions) -> Vec<ApiError> {
    let rules: Vec<Rule> = world.rules.values().cloned().collect();
    let mut notices = Vec::new();
    let all = world.sensors.values();
    for sensor in all.filter(|one| one.device == *device && one.is_on) {
        let streams = world.streams_of(sensor);
        notices.extend(needed(&rules, sensor, &streams).filter_map(|stream| {
            let why = sessions.refusal(stream.key.as_str())?;
            Some(of_stream(why, stream))
        }));
    }
    notices
}

fn needed<'a>(
    rules: &[Rule],
    sensor: &Sensor,
    streams: &'a [Stream],
) -> impl Iterator<Item = &'a Stream> + use<'a> {
    let needed = beside(rules, &sensor.id, streams);
    [needed.sound, needed.metadata].into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use bh_model::stream::StreamKind;

    use super::*;
    use crate::testing::{SENSOR, SOUND, handed, puts, with_parts};

    #[test]
    fn only_what_a_rule_wants_is_handed_to_the_pipeline() {
        let mut world = World::default();
        world.take(handed(1, true, puts()));
        with_parts(&mut world, true);
        let sensor = &world.sensors[SENSOR];
        let streams = world.streams_of(sensor);
        let mut rules: Vec<Rule> = world.rules.values().cloned().collect();
        let parts = setups(&rules, sensor, &streams);
        let kinds: Vec<StreamKind> = parts.iter().map(|part| part.kind).collect();
        assert_eq!(kinds, [StreamKind::Sound, StreamKind::Metadata]);
        assert_eq!(parts[0].id.as_str(), SOUND);
        assert_eq!(parts[0].key, "microphone:0");

        rules[0].record.sound = false;
        assert_eq!(setups(&rules, sensor, &streams).len(), 1);
        rules[0].is_on = false;
        assert!(setups(&rules, sensor, &streams).is_empty());
    }
}
