//! Everything this server was told, by its ids.

use std::collections::BTreeMap;

use bh_model::change::{Gone, Put, Revision};
use bh_model::device::{Device, Sensor};
use bh_model::id::Kind;
use bh_model::rule::Rule;
use bh_model::storage::Storage;
use bh_model::stream::Stream;
use bh_model::text::Secret;

use super::Handed;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct World {
    /// To ask with the next time.
    pub(crate) revision: Revision,
    pub(crate) storages: BTreeMap<String, Storage>,
    pub(crate) devices: BTreeMap<String, Device>,
    pub(crate) sensors: BTreeMap<String, Sensor>,
    pub(crate) streams: BTreeMap<String, Stream>,
    pub(crate) rules: BTreeMap<String, Rule>,
    /// By the id of the device.
    pub(crate) passwords: BTreeMap<String, Secret>,
    /// With which revision each thing came.
    since: BTreeMap<(&'static str, String), Revision>,
}

impl World {
    pub(crate) fn take(&mut self, handed: Handed) {
        let Handed { change, passwords } = handed;
        if change.full {
            *self = Self::default();
        }
        self.revision = change.revision;
        for gone in &change.gone {
            self.remove(gone);
        }
        for put in change.put {
            self.put(put, change.revision);
        }
        for given in passwords {
            let device = String::from(given.device);
            self.passwords.insert(device, given.password);
        }
    }

    fn put(&mut self, put: Put, revision: Revision) {
        let (kind, id) = match put {
            Put::Storage(one) => (
                Kind::Storage,
                insert(&mut self.storages, one.id.as_str(), &one),
            ),
            Put::Device(one) => {
                self.passwords.remove(one.id.as_str());
                let one = *one;
                (
                    Kind::Device,
                    insert(&mut self.devices, one.id.as_str(), &one),
                )
            }
            Put::Sensor(one) => (
                Kind::Sensor,
                insert(&mut self.sensors, one.id.as_str(), &one),
            ),
            Put::Stream(one) => (
                Kind::Stream,
                insert(&mut self.streams, one.id.as_str(), &one),
            ),
            Put::Rule(one) => (Kind::Rule, insert(&mut self.rules, one.id.as_str(), &one)),
        };
        self.since.insert((kind.as_str(), id), revision);
    }

    fn remove(&mut self, gone: &Gone) {
        let id = gone.id.as_str();
        match gone.kind {
            Kind::Storage => drop(self.storages.remove(id)),
            Kind::Device => {
                self.devices.remove(id);
                self.passwords.remove(id);
            }
            Kind::Sensor => drop(self.sensors.remove(id)),
            Kind::Stream => drop(self.streams.remove(id)),
            Kind::Rule => drop(self.rules.remove(id)),
            // Nothing of the others is for a recording server.
            _ => {}
        }
        self.since.remove(&(gone.kind.as_str(), gone.id.clone()));
    }

    /// The revision a thing came with, which its report names.
    pub(crate) fn since(&self, kind: Kind, id: &str) -> Revision {
        let known = self.since.get(&(kind.as_str(), id.to_owned()));
        known.copied().unwrap_or(self.revision)
    }

    /// All of it again, as if it had just come.
    pub(crate) fn all(&self) -> Vec<Put> {
        let storages = self.storages.values().cloned().map(Put::Storage);
        let devices = self
            .devices
            .values()
            .cloned()
            .map(Box::new)
            .map(Put::Device);
        let sensors = self.sensors.values().cloned().map(Put::Sensor);
        let streams = self.streams.values().cloned().map(Put::Stream);
        let rules = self.rules.values().cloned().map(Put::Rule);
        storages
            .chain(devices)
            .chain(sensors)
            .chain(streams)
            .chain(rules)
            .collect()
    }

    pub(crate) fn streams_of(&self, sensor: &Sensor) -> Vec<Stream> {
        let of_sensor = self.streams.values().filter(|one| one.sensor == sensor.id);
        of_sensor.cloned().collect()
    }
}

fn insert<T: Clone>(all: &mut BTreeMap<String, T>, id: &str, one: &T) -> String {
    all.insert(id.to_owned(), one.clone());
    id.to_owned()
}

#[cfg(test)]
mod tests {
    use bh_model::change::ConfigChange;

    use super::*;
    use crate::testing::{DEVICE, SENSOR, handed, puts};

    #[test]
    fn a_change_changes_only_what_it_names() {
        let mut world = World::default();
        world.take(handed(5, true, puts()));
        assert_eq!(world.revision, Revision(5));
        assert_eq!((world.devices.len(), world.streams.len()), (1, 2));
        assert_eq!(world.passwords.len(), 1);

        let mut sensor = world.sensors[SENSOR].clone();
        sensor.is_on = false;
        let change = ConfigChange {
            revision: Revision(7),
            full: false,
            put: vec![Put::Sensor(sensor.clone())],
            gone: vec![Gone {
                kind: Kind::Rule,
                id: world.rules.keys().next().unwrap().clone(),
            }],
        };
        world.take(Handed {
            change,
            passwords: Vec::new(),
        });
        assert_eq!(world.sensors[SENSOR], sensor);
        assert!(world.rules.is_empty());
        assert_eq!(world.since(Kind::Sensor, SENSOR), Revision(7));
        assert_eq!(world.since(Kind::Device, DEVICE), Revision(5));
        assert_eq!(world.passwords.len(), 1);

        // A device that comes again without a password has none any more.
        let device = Put::Device(Box::new(world.devices[DEVICE].clone()));
        let change = ConfigChange {
            revision: Revision(8),
            full: false,
            put: vec![device],
            gone: Vec::new(),
        };
        world.take(Handed {
            change,
            passwords: Vec::new(),
        });
        assert!(world.passwords.is_empty());

        world.take(handed(9, true, Vec::new()));
        assert!(world.devices.is_empty() && world.streams.is_empty());
    }
}
