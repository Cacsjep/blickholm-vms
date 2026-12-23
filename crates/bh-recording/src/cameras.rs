//! The cameras and storages of this server, made to be as the configuration says: a connection
//! for each device (`device`), the pipeline with the streams of each camera (`setup`), and the
//! folders of the recordings (`storages`). Whoever brings a new configuration calls
//! [`Cameras::apply`]; each thing is applied alone and reported to the [`Outbox`].

mod device;
mod driver;
mod parts;
mod profiles;
mod seen;
mod sessions;
mod setup;
mod storages;
mod wishes;

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_driver::{At, Device as Connected, Step};
use bh_model::action::Value;
use bh_model::change::AppliedState;
use bh_model::device::{Device, Sensor};
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::{Kind, SensorId};
use bh_model::rule::Rule;
use bh_model::stream::{Stream, StreamWish};
use bh_model::text::Word;
use bh_node::{Node, Service};
use bh_pipeline::Pipeline;
use bh_session::Task;
use tokio::sync::{Notify, Semaphore};
use tokio::task::spawn_blocking;

use crate::config::{Outbox, World};

use device::Access;
pub(crate) use driver::{Drivers, all_drivers, driver};
pub(crate) use wishes::Quiet;

/// Devices signed in to at once. The others wait for their turn.
const AT_ONCE: usize = 32;

/// Clones are the same ones.
#[derive(Clone)]
pub(crate) struct Cameras(Arc<Inner>);

struct Inner {
    node: Node,
    drivers: Drivers,
    pipeline: Arc<Pipeline>,
    outbox: Outbox,
    world: Mutex<World>,
    lines: Mutex<Lines>,
    archives: storages::Archives,
    turns: Semaphore,
}

/// Locked after `world` when both are.
#[derive(Default)]
struct Lines {
    /// By the id of the device.
    devices: BTreeMap<String, Line>,
    /// The cameras in the pipeline, with their devices.
    cameras: BTreeMap<String, (SensorId, String)>,
    /// What a device at this address showed first, by the id of the device, until the
    /// configuration names a certificate for it. Not kept on the disk.
    certificates: BTreeMap<String, (Ipv4Addr, Fingerprint)>,
    /// What each stream of ours was told last, by its id, so that a wish is brought once.
    wishes: BTreeMap<String, StreamWish>,
    /// The service stops: nothing begins any more.
    is_ended: bool,
}

struct Line {
    access: Access,
    /// Ends the pause between two tries, because the device was changed, and has a connected one
    /// told what is new.
    nudge: Arc<Notify>,
    revision: u64,
    /// Another number than before: a person wants everything tried now.
    retry: i64,
    state: LineState,
    /// Signs in and brings the wishes; `None` for a device that is switched off. Dropping it
    /// ends it.
    _task: Option<Task>,
}

/// How far a device is until its streams have a state of their own.
#[derive(Clone)]
pub(crate) enum LineState {
    Off,
    Connecting {
        step: Step,
    },
    Failed {
        step: Option<Step>,
        why: ApiError,
        /// Microseconds since 1970; `None`: only after a change.
        again_at: Option<i64>,
    },
    Connected(Connection),
}

#[derive(Clone)]
pub(crate) struct Connection {
    device: Arc<dyn Connected>,
    /// As it was when it was signed in to: a new name is no reason to start the streams anew.
    at: At,
}

/// What the media connection has to know of a camera.
pub(crate) struct Camera {
    pub(crate) sensor: Sensor,
    pub(crate) streams: Vec<Stream>,
    pub(crate) line: LineState,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Cameras {
    pub(crate) fn new(node: &Node, drivers: Drivers) -> Self {
        Self(Arc::new(Inner {
            node: node.clone(),
            drivers,
            pipeline: Arc::new(Pipeline::new()),
            outbox: Outbox::default(),
            world: Mutex::default(),
            lines: Mutex::default(),
            archives: storages::Archives::default(),
            turns: Semaphore::new(AT_ONCE),
        }))
    }

    /// The work beside the configuration: what is too old is deleted each minute.
    pub(crate) fn add(&self, service: &mut Service) {
        service.work(storages::PART, self.clone().care());
    }

    pub(crate) fn outbox(&self) -> &Outbox {
        &self.0.outbox
    }

    pub(crate) fn pipeline(&self) -> &Pipeline {
        &self.0.pipeline
    }

    pub(crate) fn world(&self) -> World {
        lock(&self.0.world).clone()
    }

    pub(crate) fn revision(&self) -> u64 {
        lock(&self.0.world).revision.0
    }

    /// Has everything be as this configuration says. What did not change goes on undisturbed.
    pub(crate) async fn apply(&self, world: World) {
        self.0.outbox.keep_only(|kind, id| match kind {
            "storage" => world.storages.contains_key(id),
            "device" => world.devices.contains_key(id),
            "sensor" => world.sensors.contains_key(id),
            "stream" => world.streams.contains_key(id),
            _ => world.rules.contains_key(id),
        });
        *lock(&self.0.world) = world;
        self.open_storages().await;
        self.settle_devices();
        self.settle_cameras(None);
        let world = lock(&self.0.world);
        for id in world.rules.keys() {
            self.said(&world, Kind::Rule, id, AppliedState::Applied);
        }
    }

    fn said(&self, world: &World, kind: Kind, id: &str, state: AppliedState) {
        let revision = world.since(kind, id);
        self.0.outbox.applied(kind, id, revision, state);
    }

    /// Begins to sign in to new and changed devices, and leaves those that are gone.
    fn settle_devices(&self) {
        let world = lock(&self.0.world);
        let mut lines = lock(&self.0.lines);
        if lines.is_ended {
            return;
        }
        lines.devices.retain(|id, _| world.devices.contains_key(id));
        // What the management server says counts from then on, also when it takes it back
        // because a person confirmed another certificate.
        lines.certificates.retain(|id, (address, _)| {
            let device = world.devices.get(id);
            device.is_some_and(|one| one.address == *address && one.seen.certificate.is_none())
        });
        lines.wishes.retain(|id, _| world.streams.contains_key(id));
        for (id, device) in &world.devices {
            let access = Access::of(device, world.passwords.get(id));
            let revision = world.since(Kind::Device, id).0;
            let retry = match device.settings.get("retry") {
                Some(Value::Whole(number)) => *number,
                _ => 0,
            };
            if let Some(line) = lines.devices.get_mut(id)
                && line.access == access
            {
                if matches!(line.state, LineState::Connected(_)) {
                    line.nudge.notify_one();
                    if line.retry != retry {
                        let all = world.sensors.values();
                        for sensor in all.filter(|sensor| sensor.device == device.id) {
                            // One that is switched off is not in the pipeline.
                            let _ = self.0.pipeline.try_now(&sensor.id);
                        }
                    }
                }
                // One that failed is tried at once, because its revision is another one, too.
                line.retry = retry;
                if line.revision != revision {
                    line.revision = revision;
                    if matches!(line.state, LineState::Failed { .. }) {
                        line.nudge.notify_one();
                    } else if matches!(line.state, LineState::Connected(_)) {
                        self.said(&world, Kind::Device, id, AppliedState::Applied);
                    }
                }
                continue;
            }
            let nudge = Arc::new(Notify::new());
            let (state, task) = if device.is_on {
                let work = device::keep(self.clone(), device.id.clone(), nudge.clone());
                let state = LineState::Connecting { step: Step::Find };
                (state, Some(Task::spawn(work)))
            } else {
                self.said(&world, Kind::Device, id, AppliedState::Applied);
                (LineState::Off, None)
            };
            // The cameras of the old one end in `settle_cameras`, for want of a connection.
            let line = Line {
                access,
                nudge,
                revision,
                retry,
                state,
                _task: task,
            };
            lines.devices.insert(id.clone(), line);
        }
    }

    /// The certificate a device has to show: that of the configuration, or the first one seen.
    fn expected(&self, device: &Device) -> Option<Fingerprint> {
        let first = || {
            let lines = lock(&self.0.lines);
            let (address, first) = lines.certificates.get(device.id.as_str())?;
            (*address == device.address).then(|| first.clone())
        };
        device.seen.certificate.clone().or_else(first)
    }

    fn remember(&self, asked: &Device, shown: &Fingerprint) {
        let world = lock(&self.0.world);
        let device = world.devices.get(asked.id.as_str());
        // The configuration may have changed since the device was asked.
        if device.is_some_and(|one| one.address == asked.address && one.seen.certificate.is_none())
        {
            let id = asked.id.as_str().to_owned();
            let first = (asked.address, shown.clone());
            lock(&self.0.lines).certificates.entry(id).or_insert(first);
        }
    }

    /// Gives the pipeline the cameras as they should be now: those of one device, or all.
    fn settle_cameras(&self, only: Option<&str>) {
        let world = lock(&self.0.world);
        let mut lines = lock(&self.0.lines);
        if lines.is_ended {
            return;
        }
        let is_meant = |device: &str| only.is_none_or(|only| only == device);
        let rules: Arc<[Rule]> = world.rules.values().cloned().collect();
        let mut running = BTreeMap::new();
        for (id, sensor) in &world.sensors {
            let device = sensor.device.as_str();
            if !is_meant(device) {
                continue;
            }
            let line = lines.devices.get(device).map(|line| &line.state);
            let state = match (line, world.devices.get(device)) {
                (Some(LineState::Connected(connection)), Some(device)) if sensor.is_on => {
                    match setup::setup(&world, device, sensor, connection, &rules) {
                        Ok(setup) => {
                            self.0.pipeline.put_camera(setup);
                            let place = (sensor.id.clone(), sensor.device.as_str().to_owned());
                            running.insert(id.clone(), place);
                            AppliedState::Applied
                        }
                        Err(error) => AppliedState::Failed { step: None, error },
                    }
                }
                (Some(LineState::Connected(_) | LineState::Off), _) => AppliedState::Applied,
                (Some(LineState::Connecting { step }), _) => match Word::parse(step.name()) {
                    Ok(step) => AppliedState::Applying { step },
                    Err(_) => continue,
                },
                (Some(LineState::Failed { step, why, .. }), _) => failed(*step, why),
                (None, _) => continue,
            };
            for (stream, _) in world
                .streams
                .iter()
                .filter(|(_, stream)| stream.sensor == sensor.id)
            {
                self.said(&world, Kind::Stream, stream, state.clone());
            }
            self.said(&world, Kind::Sensor, id, state);
        }
        lines.cameras.retain(|id, (sensor, device)| {
            let stays = !is_meant(device) || running.contains_key(id);
            if !stays {
                self.0.pipeline.remove_camera(sensor);
            }
            stays
        });
        lines.cameras.append(&mut running);
    }

    /// Takes over how far a device is. One that was removed meanwhile is left out.
    fn line(&self, id: &str, whose: &Arc<Notify>, state: LineState) {
        {
            let world = lock(&self.0.world);
            let mut lines = lock(&self.0.lines);
            // A task that is being ended may still get here when there is a new one already.
            let line = lines.devices.get_mut(id);
            let Some(line) = line.filter(|line| Arc::ptr_eq(&line.nudge, whose)) else {
                return;
            };
            let said = match &state {
                LineState::Off | LineState::Connected(_) => AppliedState::Applied,
                LineState::Connecting { step } => match Word::parse(step.name()) {
                    Ok(step) => AppliedState::Applying { step },
                    Err(_) => return,
                },
                LineState::Failed { step, why, .. } => failed(*step, why),
            };
            self.said(&world, Kind::Device, id, said);
            let is_step = matches!(state, LineState::Connecting { .. });
            line.state = state;
            if is_step {
                return;
            }
        }
        self.settle_cameras(Some(id));
    }

    pub(crate) fn camera(&self, sensor: &SensorId) -> Option<Camera> {
        let world = lock(&self.0.world);
        let sensor = world.sensors.get(sensor.as_str())?.clone();
        let lines = lock(&self.0.lines);
        let line = lines.devices.get(sensor.device.as_str())?.state.clone();
        let streams = world.streams_of(&sensor);
        Some(Camera {
            sensor,
            streams,
            line,
        })
    }

    /// Ends every stream and closes every file. Nothing begins after it.
    pub(crate) async fn end(&self) {
        {
            let mut lines = lock(&self.0.lines);
            lines.is_ended = true;
            lines.devices.clear();
        }
        let pipeline = self.0.pipeline.clone();
        if let Err(ended) = spawn_blocking(move || pipeline.shutdown()).await {
            bh_log::error!("The recordings were not closed in good order: {ended}");
        }
    }
}

fn failed(step: Option<Step>, why: &ApiError) -> AppliedState {
    AppliedState::Failed {
        step: step.and_then(|step| Word::parse(step.name()).ok()),
        error: why.clone(),
    }
}

#[cfg(test)]
mod tests;
