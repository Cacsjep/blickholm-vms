//! Storages, devices with everything below them, and rules.

use std::num::NonZeroU16;

use bh_db::{DEVICE_PAGE, Db, DbError, SealedPassword};
use bh_model::action::Value;
use bh_model::choice::Choice;
use bh_model::device::{Device, DeviceSeen, DeviceTree, Sensor, SensorUses};
use bh_model::id::{DeviceId, ServerId};
use bh_model::name::DisplayName;
use bh_model::number::{Days, Gigabytes, Pixels};
use bh_model::rule::{Rule, While};
use bh_model::storage::{Keep, Storage};
use bh_model::stream::{
    Codec, PictureSize, Profile, Stream, StreamKind, StreamOffer, StreamRole, StreamWish,
};
use bh_model::text::{DeviceText, DriverKey, LoginName, StoragePath, Word};

use super::{joining, migrated, plain, with_database};

/// A stored server with this pair of digits in its fingerprint.
pub async fn stored_server(db: &Db, pair: &str) -> ServerId {
    let server = joining(db, &format!("rec-{pair}.vms.example"), pair).await;
    db.save_server(&server).await.unwrap();
    server.id
}

pub async fn storage(db: &Db, server: &ServerId, name: &str) -> Storage {
    Storage {
        id: db.new_id().await.unwrap(),
        server: server.clone(),
        name: DisplayName::parse(name).unwrap(),
        path: StoragePath::parse(&format!("/video/{name}")).unwrap(),
        keep: Keep {
            days: Days::new(30).unwrap(),
            limit_gb: Some(Gigabytes::new(500).unwrap()),
        },
        reserve_gb: Gigabytes::new(10).unwrap(),
        is_default: false,
    }
}

/// A device with one sensor and two streams, not stored yet.
pub async fn tree(db: &Db, server: &ServerId, last: u8) -> DeviceTree {
    let device = Device {
        id: db.new_id().await.unwrap(),
        server: server.clone(),
        name: DisplayName::parse(&format!("Camera {last:03}")).unwrap(),
        driver: Word::parse("onvif").unwrap(),
        settings: [("delay".to_owned(), Value::Decimal(0.5))].into(),
        address: [192, 0, 2, last].into(),
        port: None,
        login: Some(LoginName::parse("vms").unwrap()),
        is_on: true,
        seen: DeviceSeen::default(),
    };
    let mut sensor = Sensor {
        id: db.new_id().await.unwrap(),
        device: device.id.clone(),
        number: NonZeroU16::MIN,
        key: DriverKey::parse("video_1").unwrap(),
        name: DisplayName::parse("Gate").unwrap(),
        is_on: true,
        storage: Choice::Automatic,
        uses: SensorUses::default(),
    };
    let mut streams = Vec::new();
    for name in ["Large", "Small"] {
        streams.push(Stream {
            id: db.new_id().await.unwrap(),
            sensor: sensor.id.clone(),
            key: DriverKey::parse(name).unwrap(),
            name: DisplayName::parse(name).unwrap(),
            kind: StreamKind::Video,
            profile: Profile::Ours,
            wish: StreamWish {
                codec: Some(Codec::H265),
                rate: Some(29.97),
                ..StreamWish::default()
            },
            always_runs: false,
            offer: StreamOffer::default(),
        });
    }
    sensor.uses.analysis = Choice::This(streams[1].id.clone());
    DeviceTree {
        device,
        sensors: vec![sensor],
        streams,
    }
}

async fn stored(db: &Db, id: &DeviceId) -> DeviceTree {
    db.device(id).await.unwrap().unwrap()
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_server_has_exactly_one_default_storage() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let server = stored_server(&db, "ab").await;
        let first = storage(&db, &server, "A").await;
        let mut second = storage(&db, &server, "B").await;
        db.save_storage(&first).await.unwrap();
        db.save_storage(&second).await.unwrap();
        let defaults = async || {
            let all = db.storages(&server).await.unwrap();
            all.iter().map(|one| one.is_default).collect::<Vec<_>>()
        };
        assert_eq!(defaults().await, [true, false], "the first one is it");
        db.save_storage(&first).await.unwrap();
        assert_eq!(defaults().await, [true, false], "it cannot give it up");
        second.is_default = true;
        db.save_storage(&second).await.unwrap();
        assert_eq!(defaults().await, [false, true]);
        let read = db.storage(&second.id).await.unwrap();
        assert_eq!(read.as_ref(), Some(&second));

        let mut same_name = storage(&db, &server, "A").await;
        same_name.path = StoragePath::parse("/other").unwrap();
        let error = db.save_storage(&same_name).await.unwrap_err();
        assert!(matches!(error, DbError::Duplicate { .. }), "{error}");

        assert!(db.remove_storage(&second.id).await.unwrap());
        assert!(!db.remove_storage(&second.id).await.unwrap());
        assert_eq!(defaults().await, [true], "the next one takes over");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_device_is_stored_changed_and_removed_as_a_whole() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let server = stored_server(&db, "ab").await;
        let disk = storage(&db, &server, "A").await;
        db.save_storage(&disk).await.unwrap();
        let mut tree = tree(&db, &server, 20).await;
        tree.sensors[0].storage = Choice::This(disk.id.clone());
        let id = tree.device.id.clone();
        assert_eq!(db.device(&id).await.unwrap(), None);
        db.save_device(&tree, SealedPassword::Set(&[0, 1, 255]))
            .await
            .unwrap();
        assert_eq!(stored(&db, &id).await, tree);
        let sealed = db.device_password(&id).await.unwrap();
        assert_eq!(sealed.as_deref(), Some(&[0, 1, 255][..]));

        // The chosen stream goes, another one gets its key, and the use is automatic again.
        let mut other = tree.streams.pop().unwrap();
        other.id = db.new_id().await.unwrap();
        tree.streams.push(other);
        tree.sensors[0].uses = SensorUses::default();
        tree.device.name = DisplayName::parse("Yard").unwrap();
        db.save_device(&tree, SealedPassword::Keep).await.unwrap();
        assert_eq!(stored(&db, &id).await, tree);
        assert_eq!(db.device_password(&id).await.unwrap(), sealed);

        // Another sensor takes the number of the first one.
        tree.sensors[0].id = db.new_id().await.unwrap();
        for stream in &mut tree.streams {
            stream.id = db.new_id().await.unwrap();
            stream.sensor = tree.sensors[0].id.clone();
        }
        db.save_device(&tree, SealedPassword::Clear).await.unwrap();
        assert_eq!(stored(&db, &id).await, tree);
        assert_eq!(db.device_password(&id).await.unwrap(), None);

        assert!(db.remove_storage(&disk.id).await.unwrap());
        let sensor = stored(&db, &id).await.sensors.remove(0);
        assert_eq!(sensor.storage, Choice::Automatic);

        let error = db.remove_server(&server).await.unwrap_err();
        assert!(matches!(error, DbError::BrokenLink { .. }), "{error}");
        assert!(db.remove_device(&id).await.unwrap());
        assert!(!db.remove_device(&id).await.unwrap());
        assert_eq!(db.device(&id).await.unwrap(), None);
        assert!(db.remove_server(&server).await.unwrap());
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn what_was_seen_is_written_only_when_it_is_new() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let server = stored_server(&db, "ab").await;
        let mut tree = tree(&db, &server, 20).await;
        let id = tree.device.id.clone();
        db.save_device(&tree, SealedPassword::Clear).await.unwrap();
        let old = tree.clone();
        tree.device.seen.model = Some(DeviceText::new("Model 1"));
        tree.streams[0].offer = StreamOffer {
            size: Some(PictureSize {
                width: Pixels::new(3840).unwrap(),
                height: Pixels::new(2160).unwrap(),
            }),
            rate: Some(29.97),
            role: Some(StreamRole::Large),
            ..StreamOffer::default()
        };
        let offers = [(tree.streams[0].id.clone(), tree.streams[0].offer)];
        let before = db.revision().await.unwrap();
        for _ in 0..2 {
            let seen = &tree.device.seen;
            db.save_seen(&id, seen, &offers).await.unwrap();
            assert_eq!(db.revision().await.unwrap().0, before.0 + 1);
            assert_eq!(stored(&db, &id).await, tree);
        }
        // An edit that began before does not bring the old facts back.
        db.save_device(&old, SealedPassword::Keep).await.unwrap();
        assert_eq!(stored(&db, &id).await, tree);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn sound_is_stored_and_a_stream_from_before_is_video() {
    const STREAM_KINDS: &str = include_str!("../../migrations/0005_stream_kinds.sql");
    with_database(|options| async move {
        let db = migrated(&options).await;
        let server = stored_server(&db, "ab").await;
        let mut tree = tree(&db, &server, 20).await;
        let id = tree.device.id.clone();
        let mut sound = tree.streams[0].clone();
        sound.id = db.new_id().await.unwrap();
        sound.key = DriverKey::parse("audio:1").unwrap();
        sound.name = DisplayName::parse("Sound").unwrap();
        (sound.kind, sound.profile) = (StreamKind::Sound, Profile::Camera);
        sound.wish = StreamWish::default();
        sound.offer = StreamOffer {
            codec: Some(Codec::G711U),
            sample_rate: Some(8000),
            channels: Some(1),
            ..StreamOffer::default()
        };
        tree.streams.push(sound);
        db.save_device(&tree, SealedPassword::Clear).await.unwrap();
        assert_eq!(stored(&db, &id).await.streams.len(), 3);
        for stream in stored(&db, &id).await.streams {
            assert!(tree.streams.contains(&stream), "{stream:?}");
        }

        let admin = plain(&options).await;
        let drop = "alter table bh_stream drop column kind";
        admin.batch_execute(drop).await.unwrap();
        for _ in 0..2 {
            admin.batch_execute(STREAM_KINDS).await.unwrap();
        }
        let streams = stored(&db, &id).await.streams;
        assert!(streams.iter().all(|one| one.kind == StreamKind::Video));
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn devices_are_listed_by_page() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let server = stored_server(&db, "ab").await;
        for last in 1..=(DEVICE_PAGE as u8 + 2) {
            let mut tree = tree(&db, &server, last).await;
            // Equal names are told apart by their ids.
            tree.device.name = DisplayName::parse("Camera").unwrap();
            db.save_device(&tree, SealedPassword::Clear).await.unwrap();
        }
        let first = db.devices(&server, None).await.unwrap();
        assert_eq!(first.len(), DEVICE_PAGE);
        let last = first.last().unwrap();
        let rest = db.devices(&server, Some((&last.name, &last.id))).await;
        let rest = rest.unwrap();
        assert_eq!(rest.len(), 2);
        assert!(
            rest.iter()
                .all(|one| first.iter().all(|other| other.id != one.id))
        );
        let end = &rest[1];
        let none = db.devices(&server, Some((&end.name, &end.id))).await;
        assert!(none.unwrap().is_empty());
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn the_shipped_rule_is_there_and_is_a_rule_like_any_other() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let mut rules = db.rules().await.unwrap();
        assert_eq!(rules.len(), 1);
        let mut rule = rules.remove(0);
        assert_eq!(rule, Rule::shipped(rule.id.clone()));

        rule.lasts = While::Always;
        rule.but_not = vec![db.new_id().await.unwrap()];
        rule.record.days = Some(Days::new(3).unwrap());
        db.save_rule(&rule).await.unwrap();
        let read = db.rule(&rule.id).await.unwrap();
        assert_eq!(read.as_ref(), Some(&rule));

        assert!(db.remove_rule(&rule.id).await.unwrap());
        assert!(!db.remove_rule(&rule.id).await.unwrap());
        let admin = super::plain(&options).await;
        let again = include_str!("../../migrations/0004_devices_and_rules.sql");
        admin.batch_execute(again).await.unwrap();
        assert!(db.rules().await.unwrap().is_empty(), "it came back");
    })
    .await;
}
