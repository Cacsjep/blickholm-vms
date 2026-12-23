use std::net::Ipv4Addr;
use std::num::NonZeroU16;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bh_model::change::Put;
use bh_model::id::DeviceId;
use bh_model::number::Pixels;
use bh_model::stream::{Codec, PictureSize, Profile, StreamKind};
use bh_model::text::DeviceText;
use bh_node::testing::soon;
use bh_upward::Report;
use tokio::time::sleep;

use super::*;
use crate::testing::{
    DARK, DEVICE, FULL, LARGE, LOCKED_OUT, PARTED, Rig, SENSOR, SMALL, SOUND, handed, with_parts,
};

const OTHER: &str = "00000000-0000-4000-8000-0000000000a3";
const OTHER_SENSOR: &str = "00000000-0000-4000-8000-0000000000a4";

/// Collects what is reported until it is enough.
async fn reported(cameras: &Cameras, is_enough: impl Fn(&Report) -> bool) -> Report {
    let mut all = Report::default();
    soon(async {
        while !is_enough(&all) {
            match cameras.outbox().take() {
                Some(new) => {
                    all.applied.extend(new.applied);
                    all.seen.extend(new.seen);
                    all.storages.extend(new.storages);
                }
                None => sleep(Duration::from_millis(5)).await,
            }
        }
    })
    .await;
    all
}

fn last<'a>(report: &'a Report, id: &str) -> Option<&'a AppliedState> {
    let mut of_it = report.applied.iter().rev().filter(|one| one.id == id);
    of_it.next().map(|one| &one.state)
}

#[tokio::test]
async fn a_failed_camera_does_not_stop_the_others() {
    let rig = Rig::new();
    let mut puts = rig.puts();
    for put in rig.puts() {
        match put {
            Put::Device(mut device) => {
                device.id = DeviceId::parse(OTHER).unwrap();
                device.address = LOCKED_OUT;
                puts.push(Put::Device(device));
            }
            Put::Sensor(mut sensor) => {
                sensor.id = SensorId::parse(OTHER_SENSOR).unwrap();
                sensor.device = DeviceId::parse(OTHER).unwrap();
                puts.push(Put::Sensor(sensor));
            }
            _ => {}
        }
    }
    let mut world = World::default();
    world.take(handed(3, true, puts));
    rig.cameras.apply(world.clone()).await;
    let is_failed =
        |report: &Report, id| matches!(last(report, id), Some(AppliedState::Failed { .. }));
    let report = reported(&rig.cameras, |report| {
        last(report, LARGE) == Some(&AppliedState::Applied)
            && last(report, SENSOR) == Some(&AppliedState::Applied)
            && is_failed(report, OTHER_SENSOR)
            && !report.seen.is_empty()
    })
    .await;
    assert_eq!(last(&report, DEVICE), Some(&AppliedState::Applied));
    let Some(AppliedState::Failed { step, error }) = last(&report, OTHER) else {
        panic!("{report:?}");
    };
    assert_eq!(step.as_ref().unwrap().as_str(), "sign_in");
    assert_eq!(error.code, "driver.auth.locked");
    assert_eq!(report.seen.len(), 1);
    let maker = report.seen[0].facts.maker.as_ref();
    assert_eq!(maker.map(|maker| maker.as_str()), Some("Maker"));
    assert_eq!(report.seen[0].sensors[0].streams.len(), 2);

    let sensor = SensorId::parse(SENSOR).unwrap();
    assert!(rig.cameras.pipeline().state(&sensor).is_ok());
    let other = SensorId::parse(OTHER_SENSOR).unwrap();
    let line = rig.cameras.camera(&other).unwrap().line;
    assert!(matches!(
        line,
        LineState::Failed {
            again_at: Some(_),
            ..
        }
    ));

    // Switched off it is left alone, and removed it is gone.
    let mut off = world.devices[DEVICE].clone();
    off.is_on = false;
    world.take(handed(4, false, vec![Put::Device(Box::new(off))]));
    rig.cameras.apply(world).await;
    assert!(rig.cameras.pipeline().state(&sensor).is_err());
    let line = rig.cameras.camera(&sensor).unwrap().line;
    assert!(matches!(line, LineState::Off));
    rig.cameras.apply(World::default()).await;
    assert!(rig.cameras.camera(&sensor).is_none() && rig.cameras.shelves().is_empty());
    rig.cameras.end().await;
}

#[tokio::test]
async fn a_new_device_gets_streams_of_ours_once() {
    let rig = Rig::new();
    let asked = || rig.asked.load(Ordering::Relaxed);
    let at = |address: Ipv4Addr, has_streams: bool| {
        let mut puts = rig.puts();
        puts.retain(|put| has_streams || !matches!(put, Put::Stream(_)));
        for put in &mut puts {
            if let Put::Device(device) = put {
                device.address = address;
            }
        }
        let mut world = World::default();
        // Each change has a revision of its own; what is said twice of one is sent once.
        let revision = u64::from(address.octets()[3]);
        world.take(handed(revision, true, puts));
        world
    };
    let is_seen = |report: &Report| !report.seen.is_empty();

    rig.cameras
        .apply(at(Ipv4Addr::new(192, 0, 2, 20), false))
        .await;
    let report = reported(&rig.cameras, is_seen).await;
    assert_eq!(asked(), 1);
    let streams = &report.seen[0].sensors[0].streams;
    let ours = streams.iter().filter(|one| one.profile == Profile::Ours);
    assert_eq!((ours.count(), streams.len()), (2, 4));
    assert!(report.seen[0].notices.is_empty());

    // Another address is a new connection to a device that is known.
    rig.cameras
        .apply(at(Ipv4Addr::new(192, 0, 2, 21), true))
        .await;
    reported(&rig.cameras, is_seen).await;
    assert_eq!(asked(), 1);
    // So is one that was seen, whatever became of its streams.
    let mut seen = at(Ipv4Addr::new(192, 0, 2, 22), false);
    let device = seen.devices.get_mut(DEVICE).unwrap();
    device.seen.model = Some(DeviceText::new("Fake 1"));
    let notice = ApiError::new("a.b", "No.");
    device.seen.notices = vec![notice.clone()];
    rig.cameras.apply(seen).await;
    let report = reported(&rig.cameras, is_seen).await;
    assert_eq!(report.seen[0].notices, [notice]);
    assert_eq!(asked(), 1);

    // One that refuses works with its own, and says why.
    rig.cameras.apply(at(FULL, false)).await;
    let report = reported(&rig.cameras, |report| {
        is_seen(report) && last(report, DEVICE) == Some(&AppliedState::Applied)
    })
    .await;
    assert_eq!(asked(), 2);
    let codes: Vec<&str> = report.seen[0]
        .notices
        .iter()
        .map(|why| why.code.as_str())
        .collect();
    assert_eq!(codes, ["driver.stream.profile_not_created"]);
    assert_eq!(report.seen[0].sensors[0].streams.len(), 2);
    rig.cameras.end().await;
}

#[tokio::test]
async fn a_device_has_to_show_the_certificate_that_is_remembered() {
    let rig = Rig::new();
    let certificate = |pair: &str| Fingerprint::parse(&pair.repeat(32)).unwrap();
    let show = |shown: Option<Fingerprint>| *rig.shown.lock().unwrap() = shown;
    // Another port makes a new connection to the same device.
    let world = |revision: u64, port: u16, remembered: Option<Fingerprint>| {
        let mut world = World::default();
        world.take(handed(revision, true, rig.puts()));
        let device = world.devices.get_mut(DEVICE).unwrap();
        device.port = NonZeroU16::new(port);
        device.seen.certificate = remembered;
        world
    };
    let is_seen = |report: &Report| !report.seen.is_empty();
    let fails_with = |code: &'static str| {
        move |report: &Report| match last(report, DEVICE) {
            Some(AppliedState::Failed { error, .. }) => error.code == code,
            _ => false,
        }
    };

    show(Some(certificate("ab")));
    rig.cameras.apply(world(1, 1, None)).await;
    let report = reported(&rig.cameras, is_seen).await;
    assert_eq!(report.seen[0].facts.certificate, Some(certificate("ab")));

    // The management server has not sent it down yet.
    show(Some(certificate("cd")));
    rig.cameras.apply(world(2, 2, None)).await;
    let report = reported(&rig.cameras, fails_with("driver.tls.changed")).await;
    assert!(report.seen.is_empty());

    // A person confirmed the new one.
    rig.cameras
        .apply(world(3, 2, Some(certificate("cd"))))
        .await;
    let report = reported(&rig.cameras, is_seen).await;
    assert_eq!(report.seen[0].facts.certificate, Some(certificate("cd")));

    show(None);
    let without = world(4, 4, Some(certificate("cd")));
    rig.cameras.apply(without).await;
    reported(&rig.cameras, fails_with("driver.tls.lost")).await;
    // And confirmed that there is none any more: the first one is forgotten, too.
    rig.cameras.apply(world(5, 4, None)).await;
    let report = reported(&rig.cameras, is_seen).await;
    assert_eq!(report.seen[0].facts.certificate, None);
    rig.cameras.end().await;
}

#[tokio::test]
async fn a_wish_is_brought_once_and_what_is_refused_is_a_notice() {
    let rig = Rig::new();
    // The large stream is ours, and the small one was there before.
    let world = |revision: u64, port: u16, large: StreamWish| {
        let mut world = World::default();
        world.take(handed(revision, true, rig.puts()));
        world.devices.get_mut(DEVICE).unwrap().port = NonZeroU16::new(port);
        let stream = world.streams.get_mut(LARGE).unwrap();
        (stream.profile, stream.wish) = (Profile::Ours, large);
        world.streams.get_mut(SMALL).unwrap().wish.gop = Some(10);
        world
    };
    let told = || rig.told.lock().unwrap().len();
    let is_seen = |report: &Report| !report.seen.is_empty();
    let codes = |report: &Report| -> Vec<String> {
        let notices = report.seen.last().unwrap().notices.iter();
        notices.map(|one| one.code.clone()).collect()
    };
    let sensor = SensorId::parse(SENSOR).unwrap();
    let ended = |id: &str| {
        let state = rig.cameras.pipeline().state(&sensor).ok()?;
        let stream = state.streams.iter().find(|one| one.stream.as_str() == id)?;
        let is_ready = stream.start.is_some();
        is_ready.then_some(stream.counts.ended)
    };

    rig.cameras.apply(world(1, 1, StreamWish::default())).await;
    reported(&rig.cameras, is_seen).await;
    soon(async {
        while ended(LARGE).is_none() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_eq!(told(), 0);

    let h265 = StreamWish {
        codec: Some(Codec::H265),
        ..StreamWish::default()
    };
    rig.cameras.apply(world(2, 1, h265)).await;
    let report = reported(&rig.cameras, is_seen).await;
    assert_eq!((told(), codes(&report)), (1, Vec::new()));
    let sent = &report.seen[0].sensors[0].streams[0];
    assert_eq!(sent.offer.codec, Some(Codec::H265));
    // Only the session of this stream begins anew.
    soon(async {
        while ended(LARGE) != Some(1) {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_ne!(ended(SMALL), Some(1));

    // Neither the same configuration nor a new connection brings it again.
    rig.cameras.apply(world(3, 1, h265)).await;
    rig.cameras.apply(world(4, 2, h265)).await;
    reported(&rig.cameras, is_seen).await;

    let side = Pixels::new(640).unwrap();
    let refused = StreamWish {
        size: Some(PictureSize {
            width: side,
            height: side,
        }),
        kilobits: Some(4_000),
        ..h265
    };
    rig.cameras.apply(world(5, 2, refused)).await;
    let report = reported(&rig.cameras, is_seen).await;
    assert_eq!(told(), 2);
    assert_eq!(
        codes(&report),
        ["driver.setting.out_of_range", "camera.took_other"]
    );
    let notice = &report.seen[0].notices[0];
    assert_eq!(notice.values["stream_id"], LARGE);
    assert_eq!(notice.values["name"], "large");

    // Automatic again: nothing is sent, and the notices are over.
    rig.cameras.apply(world(6, 2, StreamWish::default())).await;
    let report = reported(&rig.cameras, is_seen).await;
    assert_eq!((told(), codes(&report)), (2, Vec::new()));
    rig.cameras.end().await;
}

#[tokio::test]
async fn a_person_can_have_everything_tried_now() {
    let rig = Rig::new();
    let world = |revision: u64, address: Ipv4Addr, retry: Option<i64>| {
        let mut world = World::default();
        world.take(handed(revision, true, rig.puts()));
        let device = world.devices.get_mut(DEVICE).unwrap();
        device.address = address;
        let retry = retry.map(|number| ("retry".to_owned(), Value::Whole(number)));
        device.settings.extend(retry);
        world
    };
    let is_failed =
        |report: &Report| matches!(last(report, DEVICE), Some(AppliedState::Failed { .. }));
    // Without being asked it would wait for five minutes.
    rig.cameras.apply(world(1, LOCKED_OUT, None)).await;
    reported(&rig.cameras, is_failed).await;
    rig.cameras.apply(world(2, LOCKED_OUT, Some(1))).await;
    reported(&rig.cameras, is_failed).await;

    let sensor = SensorId::parse(SENSOR).unwrap();
    let tries = || {
        let state = rig.cameras.pipeline().state(&sensor).ok()?;
        let mut streams = state.streams.iter();
        let large = streams.find(|one| one.stream.as_str() == LARGE)?;
        Some(large.counts.ended)
    };
    let tried = async |times: u32| {
        soon(async {
            while tries() != Some(times) {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    };
    // The number a new line begins with asks for nothing.
    rig.cameras.apply(world(3, DARK, Some(1))).await;
    tried(1).await;
    rig.cameras.apply(world(4, DARK, Some(1))).await;
    sleep(Duration::from_millis(50)).await;
    assert_eq!(tries(), Some(1));
    rig.cameras.apply(world(5, DARK, Some(2))).await;
    tried(2).await;
    let line = rig.cameras.camera(&sensor).unwrap().line;
    assert!(matches!(line, LineState::Connected(_)));
    rig.cameras.end().await;
}

#[tokio::test]
async fn sound_that_the_camera_does_not_give_is_a_notice() {
    let rig = Rig::new();
    let world = |revision: u64, is_heard: bool| {
        let mut world = World::default();
        world.take(handed(revision, true, rig.puts()));
        world.devices.get_mut(DEVICE).unwrap().address = PARTED;
        with_parts(&mut world, is_heard);
        world
    };
    let has_notice = |report: &Report| report.seen.iter().any(|one| !one.notices.is_empty());

    rig.cameras.apply(world(1, true)).await;
    let report = reported(&rig.cameras, |report| {
        has_notice(report) && last(report, SENSOR) == Some(&AppliedState::Applied)
    })
    .await;
    let seen = report.seen.last().unwrap();
    let kinds: Vec<_> = seen.sensors[0].streams.iter().map(|one| one.kind).collect();
    let (video, sound, metadata) = (StreamKind::Video, StreamKind::Sound, StreamKind::Metadata);
    assert_eq!(kinds, [video, video, sound, metadata]);
    let offer = seen.sensors[0].streams[3].offer;
    assert_eq!(offer.codec, Some(Codec::OnvifMetadata));
    let [notice] = &seen.notices[..] else {
        panic!("{seen:?}");
    };
    assert_eq!(notice.code, "driver.device.sessions_full");
    assert_eq!(notice.values["stream_id"], SOUND);
    assert_eq!(notice.values["name"], "microphone:0");
    let sensor = SensorId::parse(SENSOR).unwrap();
    let line = rig.cameras.camera(&sensor).unwrap().line;
    assert!(matches!(line, LineState::Connected(_)));

    // No rule wants the sound any more.
    rig.cameras.apply(world(2, false)).await;
    let report = reported(&rig.cameras, |report| !report.seen.is_empty()).await;
    assert!(report.seen[0].notices.is_empty());
    rig.cameras.end().await;
}

#[tokio::test]
async fn the_first_storage_is_made_and_offered() {
    let rig = Rig::new();
    rig.cameras.offer_storage();
    let report = reported(&rig.cameras, |report| !report.storages.is_empty()).await;
    let path = std::path::Path::new(report.storages[0].path.as_str());
    assert!(path.is_absolute() && path.is_dir());

    // A path that is not whole is refused, and the rest goes on.
    let mut world = World::default();
    world.take(handed(1, true, crate::testing::puts()));
    rig.cameras.apply(world).await;
    let id = crate::testing::STORAGE;
    let report = reported(&rig.cameras, |report| last(report, id).is_some()).await;
    let Some(AppliedState::Failed { error, .. }) = last(&report, id) else {
        panic!("{report:?}");
    };
    assert_eq!(error.code, "storage.not_absolute");
    rig.cameras.offer_storage();
    rig.cameras.end().await;
}
