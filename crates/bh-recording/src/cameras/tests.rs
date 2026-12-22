use std::time::Duration;

use bh_model::change::Put;
use bh_model::id::DeviceId;
use bh_node::testing::soon;
use tokio::time::sleep;

use super::*;
use crate::config::Report;
use crate::testing::{DEVICE, LARGE, LOCKED_OUT, Rig, SENSOR, handed};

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
