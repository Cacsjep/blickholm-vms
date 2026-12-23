use super::*;
use crate::stream::Codec;
use crate::stream::tests::{beside as other, stream};

fn id(number: u8) -> String {
    format!("00000000-0000-4000-8000-0000000000{number:02}")
}

fn camera(number: u8) -> SensorId {
    SensorId::parse(&id(number)).unwrap()
}

fn rule(number: u8, lasts: While, record: Record) -> Rule {
    Rule {
        lasts,
        record,
        ..Rule::shipped(RuleId::parse(&id(number)).unwrap())
    }
}

fn days(number: i64) -> Option<Days> {
    Some(Days::new(number).unwrap())
}

#[test]
fn the_shipped_rule_waits_for_motion_with_ten_seconds_at_hand() {
    let rules = [rule(1, While::Motion, Record::default())];
    let still = wanted(&rules, &camera(1), false);
    assert_eq!(still.len(), 1);
    assert_eq!(still[0].stream, RecordedStream::Large);
    assert_eq!(still[0].before.get(), 10);
    assert_eq!(still[0].before_from, BeforeFrom::SameStream);
    assert_eq!(still[0].now, None);

    let moving = wanted(&rules, &camera(1), true).remove(0);
    let now = moving.now.unwrap();
    assert_eq!((moving.before.get(), now.after.get()), (10, 10));
    assert_eq!(now.rules, [rules[0].id.clone()]);
    let storage_days = Days::new(30).unwrap();
    assert_eq!(now.kept(storage_days), storage_days);
    assert_eq!(now.storage, None);
}

#[test]
fn always_records_without_seconds_before_or_after() {
    let rules = [rule(1, While::Always, Record::default())];
    for motion in [false, true] {
        let found = wanted(&rules, &camera(1), motion).remove(0);
        assert_eq!(found.before, SecondsBefore::NONE);
        assert_eq!(found.now.unwrap().after, SecondsAfter::NONE);
    }
}

#[test]
fn a_day_of_everything_and_a_month_of_motion_on_one_camera() {
    let long = DisplayName::parse("Long").unwrap();
    let everything = Record {
        days: days(1),
        storage: Some(DisplayName::parse("Short").unwrap()),
        ..Record::default()
    };
    let motion = Record {
        days: days(30),
        storage: Some(long.clone()),
        sound: true,
        ..Record::default()
    };
    let rules = [
        rule(1, While::Always, everything),
        rule(2, While::Motion, motion),
    ];
    let storage_days = Days::new(7).unwrap();
    let still = wanted(&rules, &camera(1), false).remove(0);
    assert_eq!(still.before.get(), 10);
    let now = still.now.unwrap();
    assert_eq!((now.kept(storage_days).get(), now.sound), (1, false));

    let found = wanted(&rules, &camera(1), true);
    assert_eq!(found.len(), 1, "written once");
    let now = found[0].now.clone().unwrap();
    assert_eq!((now.kept(storage_days).get(), now.sound), (30, true));
    assert_eq!(now.storage, Some(long));
    assert_eq!(now.rules.len(), 2);
}

#[test]
fn the_days_of_the_storage_count_when_a_rule_leaves_them_open() {
    let short = Record {
        days: days(2),
        ..Record::default()
    };
    let rules = [
        rule(1, While::Always, short),
        rule(2, While::Always, Record::default()),
    ];
    let now = wanted(&rules, &camera(1), false).remove(0).now.unwrap();
    assert_eq!(now.kept(Days::new(1).unwrap()).get(), 2);
    assert_eq!(now.kept(Days::new(30).unwrap()).get(), 30);
}

#[test]
fn a_rule_is_for_its_cameras_only() {
    let mut chosen = rule(1, While::Always, Record::default());
    chosen.cameras = Cameras::These(vec![camera(1), camera(2)]);
    chosen.but_not = vec![camera(2)];
    let is_recorded =
        |rule: &Rule, number| !wanted(std::slice::from_ref(rule), &camera(number), true).is_empty();
    assert!(is_recorded(&chosen, 1));
    assert!(!is_recorded(&chosen, 2), "excepted");
    assert!(!is_recorded(&chosen, 3), "not named");
    chosen.is_on = false;
    assert!(!is_recorded(&chosen, 1), "switched off");
    assert!(wanted(&[], &camera(1), true).is_empty());
}

#[test]
fn both_streams_are_recorded_when_rules_name_both() {
    let small = Record {
        stream: RecordedStream::Small,
        before_from: BeforeFrom::Small,
        ..Record::default()
    };
    let rules = [
        rule(1, While::Motion, small),
        rule(2, While::Always, Record::default()),
    ];
    let found = wanted(&rules, &camera(1), false);
    let streams: Vec<_> = found
        .iter()
        .map(|one| (one.stream, one.before_from, one.now.is_some()))
        .collect();
    assert_eq!(streams[0].0, RecordedStream::Large);
    assert!(streams[0].2);
    assert_eq!(
        streams[1],
        (RecordedStream::Small, BeforeFrom::Small, false)
    );
}

#[test]
fn a_rule_goes_through_json() {
    let mut sent = rule(1, While::Motion, Record::default());
    let json = serde_json::to_string(&sent).unwrap();
    assert!(json.contains(r#""cameras":{"which":"any"},"but_not":[],"while":"motion""#));
    assert_eq!(serde_json::from_str::<Rule>(&json).unwrap(), sent);
    assert!(serde_json::from_str::<Rule>(&json.replace("\"before\":10", "\"before\":31")).is_err());

    sent.cameras = Cameras::These(vec![camera(1)]);
    let json = serde_json::to_string(&sent).unwrap();
    assert_eq!(serde_json::from_str::<Rule>(&json).unwrap(), sent);
    let many = vec![format!("\"{}\"", id(1)); MAX_SENSORS + 1].join(",");
    let json = json.replace("\"but_not\":[]", &format!("\"but_not\":[{many}]"));
    assert!(serde_json::from_str::<Rule>(&json).is_err());
}

#[test]
fn sound_and_metadata_are_the_first_of_their_kind_when_a_rule_wants_them() {
    let streams = [
        stream(1, None),
        other(5, StreamKind::Metadata, Codec::OnvifMetadata),
        other(4, StreamKind::Sound, Codec::Aac),
        other(3, StreamKind::Sound, Codec::G711U),
        other(2, StreamKind::Metadata, Codec::OnvifMetadata),
    ];
    let mut turned = streams.clone();
    turned.reverse();
    let record = |sound, metadata| Record {
        sound,
        metadata,
        ..Record::default()
    };
    let needed = |rules: &[Rule], streams: &[Stream]| {
        let found = beside(rules, &camera(1), streams);
        let name = |one: Option<&Stream>| one.map(|one| one.name.as_str().to_owned());
        (name(found.sound), name(found.metadata))
    };
    let (sound, metadata) = (Some("Stream 3".to_owned()), Some("Stream 2".to_owned()));

    let only_sound = rule(1, While::Motion, record(true, false));
    let only_metadata = rule(2, While::Always, record(false, true));
    let neither = rule(3, While::Always, record(false, false));
    for streams in [&streams, &turned] {
        let one = std::slice::from_ref(&only_sound);
        assert_eq!(needed(one, streams), (sound.clone(), None));
        let both = [only_sound.clone(), only_metadata.clone()];
        assert_eq!(needed(&both, streams), (sound.clone(), metadata.clone()));
        assert_eq!(
            needed(std::slice::from_ref(&neither), streams),
            (None, None)
        );
    }
    // The camera has neither, and a rule that is off or for others needs nothing.
    let all = [only_sound.clone(), only_metadata];
    assert_eq!(needed(&all, &streams[..1]), (None, None));
    let mut off = only_sound.clone();
    off.is_on = false;
    let mut elsewhere = only_sound;
    elsewhere.but_not = vec![camera(1)];
    assert_eq!(needed(&[off, elsewhere], &streams), (None, None));
}
