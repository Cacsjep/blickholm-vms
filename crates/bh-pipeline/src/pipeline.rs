//! What the recording server calls.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bh_archive::{GapReason, Storage};
use bh_media::Frame;
use bh_model::error::ApiError;
use bh_model::id::{SensorId, StorageId, StreamId};
use bh_model::name::DisplayName;
use bh_model::number::Days;
use bh_worker_link::Analysis;
use tokio::sync::{broadcast, watch};

use crate::camera::Camera;
use crate::disk::Disk;
use crate::motion::{Motion, MotionEvent};
use crate::setup::CameraSetup;
use crate::state::CameraState;
use crate::storages::Storages;
use crate::viewer::Viewer;

/// Motion events waiting for a listener. One that is slower loses the oldest.
const EVENTS: usize = 4_096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineError {
    UnknownCamera(SensorId),
    UnknownStream(StreamId),
    /// The system gave no thread for a disk.
    NoThread(String),
}

impl PipelineError {
    /// The code a page looks its text up by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownCamera(_) => "pipeline.unknown_camera",
            Self::UnknownStream(_) => "pipeline.unknown_stream",
            Self::NoThread(_) => "pipeline.no_thread",
        }
    }

    /// Code, values and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::UnknownCamera(id) => answer.with("id", id.as_str()),
            Self::UnknownStream(id) => answer.with("id", id.as_str()),
            Self::NoThread(reason) => answer.with("reason", reason.clone()),
        }
    }
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCamera(_) => f.write_str(
                "This recording server does not have the camera: it was removed, or it belongs to \
                 another server.",
            ),
            Self::UnknownStream(_) => f.write_str(
                "The camera does not have this stream: its streams were changed, so load the page \
                 again.",
            ),
            Self::NoThread(reason) => write!(
                f,
                "The storage cannot be used, because the system gave no thread for it ({reason}): \
                 restart the recording server."
            ),
        }
    }
}

impl std::error::Error for PipelineError {}

/// All cameras of a recording server. Its methods return at once, except [`Pipeline::shutdown`],
/// and are called inside the runtime.
pub struct Pipeline {
    cameras: Mutex<BTreeMap<String, Arc<Camera>>>,
    storages: Arc<Storages>,
    memory: Arc<AtomicUsize>,
    events: broadcast::Sender<MotionEvent>,
    /// `None`: no pictures are looked at.
    analysis: Option<Arc<dyn Analysis>>,
}

impl Default for Pipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            cameras: Mutex::new(BTreeMap::new()),
            storages: Arc::default(),
            memory: Arc::default(),
            events: broadcast::Sender::new(EVENTS),
            analysis: None,
        }
    }

    /// Motion is found in the pictures, by the workers behind this.
    pub fn with_analysis(analysis: Arc<dyn Analysis>) -> Self {
        let mut pipeline = Self::new();
        pipeline.analysis = Some(analysis);
        pipeline
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Arc<Camera>>> {
        self.cameras.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn camera(&self, sensor: &SensorId) -> Result<Arc<Camera>, PipelineError> {
        self.lock()
            .get(sensor.as_str())
            .cloned()
            .ok_or_else(|| PipelineError::UnknownCamera(sensor.clone()))
    }

    /// Adds a storage, or changes its name and days. Storages come before the cameras.
    pub fn put_storage(
        &self,
        id: StorageId,
        name: DisplayName,
        days: Days,
        archive: Arc<Storage>,
    ) -> Result<(), PipelineError> {
        let old = self
            .storages
            .put(id, name, days, archive)
            .map_err(|error| PipelineError::NoThread(error.to_string()))?;
        self.storages_changed(old);
        Ok(())
    }

    /// What is recorded there goes on in the camera's own storage, or stops when it was that.
    pub fn remove_storage(&self, id: &StorageId) {
        let old = self.storages.remove(id);
        self.storages_changed(old);
    }

    /// The old disk ends by itself once no recording uses it.
    fn storages_changed(&self, old: Option<Arc<Disk>>) {
        for camera in self.lock().values() {
            camera.look_again();
        }
        drop(old);
    }

    /// Adds a camera or changes it. Rules, parts, storage and sensitivity change while it runs;
    /// another device or other video streams begin anew, and its viewers have to come again.
    pub fn put_camera(&self, setup: CameraSetup) {
        let mut cameras = self.lock();
        let id = setup.sensor.as_str().to_owned();
        if let Some(camera) = cameras.get(&id) {
            if camera.change(&setup) {
                return;
            }
            camera.stop(GapReason::StreamLost);
        }
        let camera = Camera::start(
            setup,
            self.storages.clone(),
            &self.memory,
            self.events.clone(),
            self.analysis.as_ref(),
        );
        cameras.insert(id, camera);
    }

    /// Its recordings stay.
    pub fn remove_camera(&self, sensor: &SensorId) {
        if let Some(camera) = self.lock().remove(sensor.as_str()) {
            camera.stop(GapReason::Disabled);
        }
    }

    /// A viewer of a stream, which runs for as long as the viewer is held. Sound and metadata run
    /// only while a rule wants them, too.
    pub fn view(&self, sensor: &SensorId, stream: &StreamId) -> Result<Viewer, PipelineError> {
        self.camera(sensor)?
            .hub(stream)
            .map(|hub| hub.join())
            .ok_or_else(|| PipelineError::UnknownStream(stream.clone()))
    }

    /// The last key frame of a stream since the start of the server, also when it does not run.
    pub fn last_known(
        &self,
        sensor: &SensorId,
        stream: &StreamId,
    ) -> Result<Option<Arc<Frame>>, PipelineError> {
        self.camera(sensor)?
            .hub(stream)
            .map(|hub| hub.last_known())
            .ok_or_else(|| PipelineError::UnknownStream(stream.clone()))
    }

    /// The value of motion while a person sets the sensitivity. Motion is looked for as long as it
    /// is held, also when no rule asks for it.
    pub fn watch_motion(&self, sensor: &SensorId) -> Result<MotionWatch, PipelineError> {
        let camera = self.camera(sensor)?;
        camera.watch(true);
        Ok(MotionWatch {
            now: camera.motion.watch(),
            camera: Arc::downgrade(&camera),
        })
    }

    /// Motion on and off at all cameras, from now on.
    pub fn motion_events(&self) -> broadcast::Receiver<MotionEvent> {
        self.events.subscribe()
    }

    /// Tries the streams of a camera now that wait after a failure or were given up.
    pub fn try_now(&self, sensor: &SensorId) -> Result<(), PipelineError> {
        self.camera(sensor)?.try_now();
        Ok(())
    }

    pub fn state(&self, sensor: &SensorId) -> Result<CameraState, PipelineError> {
        Ok(self.camera(sensor)?.state())
    }

    pub fn states(&self) -> Vec<CameraState> {
        let cameras: Vec<Arc<Camera>> = self.lock().values().cloned().collect();
        cameras.iter().map(|camera| camera.state()).collect()
    }

    /// Ends all streams, closes all files and ends the workers. It waits for the disks: an async caller runs it on a
    /// blocking thread.
    pub fn shutdown(&self) {
        for camera in std::mem::take(&mut *self.lock()).into_values() {
            camera.stop(GapReason::ServerStopped);
        }
        for disk in self.storages.take_all() {
            disk.stop();
        }
        if let Some(analysis) = &self.analysis {
            analysis.stop();
        }
    }
}

impl Drop for Pipeline {
    /// Without waiting for the disks, which finish by themselves.
    fn drop(&mut self) {
        for camera in std::mem::take(&mut *self.lock()).into_values() {
            camera.stop(GapReason::ServerStopped);
        }
    }
}

pub struct MotionWatch {
    now: watch::Receiver<Motion>,
    camera: Weak<Camera>,
}

impl MotionWatch {
    pub fn now(&self) -> Motion {
        *self.now.borrow()
    }

    /// The next value; those that came while nobody asked are left out. `None`: the camera was
    /// removed.
    pub async fn next(&mut self) -> Option<Motion> {
        self.now.changed().await.ok()?;
        Some(*self.now.borrow_and_update())
    }
}

impl Drop for MotionWatch {
    fn drop(&mut self) {
        if let Some(camera) = self.camera.upgrade() {
            camera.watch(false);
        }
    }
}
