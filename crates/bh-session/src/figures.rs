//! What the state of a camera says of the disk. A page asks for the state every few seconds, so
//! this is read seldom and remembered between.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bh_archive::ArchiveError;
use bh_media::UtcMicros;
use bh_model::id::SensorId;
use serde::Serialize;

use super::Cameras;
use super::shelf::{Outcome, Shelf, on_disk};
use super::stamp::{iso, up};

/// How long it counts, also when it could not be read.
const FRESH: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) struct Figures {
    /// The oldest recording.
    recorded_from: Option<String>,
    storages: Vec<StorageTold>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct StorageTold {
    storage: String,
    path: String,
    /// Of all recordings in it.
    bytes: u64,
    free: Option<u64>,
    total: Option<u64>,
}

/// Held while the disk is read, so that whoever asks meanwhile waits for the same answer.
type Entry = Arc<tokio::sync::Mutex<Option<(Instant, Figures)>>>;

/// One entry for each camera that was asked for.
#[derive(Default)]
pub(super) struct Remembered(Mutex<BTreeMap<String, (SensorId, Entry)>>);

impl Remembered {
    pub(super) async fn of(
        &self,
        cameras: &Arc<dyn Cameras>,
        sensor: &SensorId,
        now: Instant,
    ) -> Figures {
        let entry = self.entry(cameras, sensor);
        let mut known = entry.lock().await;
        if let Some((since, figures)) = &*known
            && now.saturating_duration_since(*since) < FRESH
        {
            return figures.clone();
        }
        let (for_disk, of) = (cameras.clone(), sensor.clone());
        let read = on_disk(move || read(&*for_disk, &of)).await;
        let figures = read.unwrap_or_else(|why| {
            bh_log::warn!("{}", why.error);
            Figures::default()
        });
        *known = Some((now, figures.clone()));
        figures
    }

    /// The camera is gone.
    pub(super) fn forget(&self, sensor: &SensorId) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.remove(sensor.as_str());
    }

    fn entry(&self, cameras: &Arc<dyn Cameras>, sensor: &SensorId) -> Entry {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, entry)) = all.get(sensor.as_str()) {
            return entry.clone();
        }
        // Before one is added those of removed cameras go, so there are never more than cameras.
        all.retain(|_, (known, _)| cameras.camera(known).is_some());
        let entry = Entry::default();
        let id = sensor.as_str().to_owned();
        all.insert(id, (sensor.clone(), entry.clone()));
        entry
    }
}

fn read(cameras: &dyn Cameras, sensor: &SensorId) -> Result<Figures, ArchiveError> {
    let mut shelf = Shelf::open(cameras, sensor, None);
    let first = match UtcMicros::new(0) {
        Ok(first) => shelf.seek(first)?.hole().and_then(|(_, _, after)| after),
        Err(_) => None,
    };
    let storages = cameras.storages().into_iter().map(|one| {
        let space = one.archive.space().ok();
        StorageTold {
            storage: one.id.as_str().to_owned(),
            path: one.path.as_str().to_owned(),
            bytes: one.archive.bytes(),
            free: space.map(|space| space.free),
            total: space.map(|space| space.total),
        }
    });
    Ok(Figures {
        recorded_from: first.and_then(|first| iso(up(first.get()))),
        storages: storages.collect(),
    })
}

#[cfg(test)]
mod tests {
    use bh_node::testing::Folder;

    use super::*;
    use crate::state::whole;
    use crate::testing::{Fake, SENSOR};

    #[tokio::test]
    async fn two_reads_in_a_row_touch_the_disk_once() {
        let folder = Folder::new();
        let fake = Arc::new(Fake::new(true, &folder));
        let cameras: Arc<dyn Cameras> = fake.clone();
        let sensor = SensorId::parse(SENSOR).unwrap();
        let remembered = Remembered::default();
        let mut told = Vec::new();
        let mut touched = Vec::new();
        for _ in 0..2 {
            let state = whole(&cameras, &sensor, &remembered).await.unwrap();
            told.push(serde_json::to_value(state).unwrap());
            touched.push(fake.touched());
        }
        assert!(touched[0] > 0);
        assert_eq!(touched[0], touched[1]);
        assert_eq!(told[0]["storages"].as_array().unwrap().len(), 1);
        assert_eq!(told[0]["storages"], told[1]["storages"]);
        // What runs is asked for each time.
        assert_ne!(
            told[0]["streams"][0]["bytes"],
            told[1]["streams"][0]["bytes"]
        );
    }

    #[tokio::test]
    async fn it_is_read_again_after_a_while_and_forgotten_with_the_camera() {
        let folder = Folder::new();
        let fake = Arc::new(Fake::new(false, &folder));
        let cameras: Arc<dyn Cameras> = fake.clone();
        let sensor = SensorId::parse(SENSOR).unwrap();
        let remembered = Remembered::default();
        let start = Instant::now();
        let figures = remembered.of(&cameras, &sensor, start).await;
        assert!(figures.recorded_from.is_some());
        let once = fake.touched();
        let nearly = start + FRESH - Duration::from_millis(1);
        assert_eq!(remembered.of(&cameras, &sensor, nearly).await, figures);
        assert_eq!(fake.touched(), once);
        remembered.of(&cameras, &sensor, start + FRESH).await;
        assert_eq!(fake.touched(), 2 * once);

        let gone = SensorId::parse("00000000-0000-4000-8000-0000000000ff").unwrap();
        remembered.of(&cameras, &gone, start).await;
        assert!(whole(&cameras, &gone, &remembered).await.is_none());
        assert_eq!(remembered.0.lock().unwrap().len(), 1);
    }
}
