//! What is configured, kept in memory: which device a camera belongs to, and which server and
//! site that lies at. Only what changed since the last time is read from the database.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_db::Db;
use bh_model::change::{ConfigChange, Put, Revision};
use bh_model::device::{Device, Sensor};
use bh_model::error::ApiError;
use bh_model::id::{Kind, SiteId};
use bh_model::server::Server;
use bh_model::site::{Site, line};
use bh_model::storage::Storage;
use bh_model::stream::Stream;

use crate::query_error;

/// The things of one recording server, each by its id.
#[derive(Clone, Default)]
pub struct Part {
    revision: Revision,
    pub(crate) storages: BTreeMap<String, Storage>,
    pub(crate) devices: BTreeMap<String, Device>,
    pub(crate) sensors: BTreeMap<String, Sensor>,
    pub(crate) streams: BTreeMap<String, Stream>,
}

/// The installation at one moment.
#[derive(Clone, Default)]
pub struct World {
    /// Which database it was read from.
    generation: u64,
    revision: Revision,
    sites: Vec<Site>,
    servers: BTreeMap<String, Server>,
    parts: BTreeMap<String, Arc<Part>>,
}

/// The last world that was read. Clones are the same one.
#[derive(Clone, Default)]
pub(crate) struct Worlds(Arc<Mutex<Arc<World>>>);

impl Worlds {
    /// The world as it is now in this database.
    pub(crate) async fn now(&self, generation: u64, db: &Db) -> Result<Arc<World>, ApiError> {
        let failed = |why| query_error(&why);
        // Read first: what changes from here on is read again the next time.
        let revision = db.revision().await.map_err(failed)?;
        let sites = db.sites().await.map_err(failed)?;
        let servers = db.servers().await.map_err(failed)?;
        let known = Arc::clone(&self.lock());
        let mut next = if known.generation == generation {
            World::clone(&known)
        } else {
            World::default()
        };
        let is_behind = next.revision != revision;
        let mut parts = BTreeMap::new();
        for server in &servers {
            let id = server.id.as_str();
            let mut part = next.parts.remove(id).unwrap_or_default();
            if is_behind || part.revision == Revision::default() {
                let read = db.server_part(&server.id, part.revision).await;
                Arc::make_mut(&mut part).apply(read.map_err(failed)?.change);
            }
            parts.insert(id.to_owned(), part);
        }
        let servers = servers.into_iter();
        let next = Arc::new(World {
            generation,
            revision,
            sites,
            servers: servers
                .map(|one| (one.id.as_str().to_owned(), one))
                .collect(),
            parts,
        });
        let mut kept = self.lock();
        // Somebody else may have read a later one meanwhile.
        if (generation, revision) >= (kept.generation, kept.revision) {
            *kept = Arc::clone(&next);
        }
        Ok(next)
    }

    fn lock(&self) -> MutexGuard<'_, Arc<World>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Part {
    fn apply(&mut self, change: ConfigChange) {
        if change.full {
            *self = Self::default();
        }
        self.revision = change.revision;
        for gone in change.gone {
            match gone.kind {
                Kind::Storage => drop(self.storages.remove(&gone.id)),
                Kind::Device => drop(self.devices.remove(&gone.id)),
                Kind::Sensor => drop(self.sensors.remove(&gone.id)),
                Kind::Stream => drop(self.streams.remove(&gone.id)),
                _ => {}
            }
        }
        for put in change.put {
            match put {
                Put::Storage(one) => drop(self.storages.insert(one.id.as_str().to_owned(), one)),
                Put::Device(one) => drop(self.devices.insert(one.id.as_str().to_owned(), *one)),
                Put::Sensor(one) => drop(self.sensors.insert(one.id.as_str().to_owned(), one)),
                Put::Stream(one) => drop(self.streams.insert(one.id.as_str().to_owned(), one)),
                // Every server has all of them, so they are read where they are needed.
                Put::Rule(_) => {}
            }
        }
    }

    pub(crate) fn has(&self, kind: Kind, id: &str) -> bool {
        match kind {
            Kind::Storage => self.storages.contains_key(id),
            Kind::Device => self.devices.contains_key(id),
            Kind::Sensor => self.sensors.contains_key(id),
            Kind::Stream => self.streams.contains_key(id),
            _ => false,
        }
    }

    fn ids(&self, kind: Kind) -> Vec<&String> {
        match kind {
            Kind::Storage => self.storages.keys().collect(),
            Kind::Device => self.devices.keys().collect(),
            Kind::Sensor => self.sensors.keys().collect(),
            Kind::Stream => self.streams.keys().collect(),
            _ => Vec::new(),
        }
    }

    /// In the order of their numbers.
    pub(crate) fn sensors_of(&self, device: &Device) -> Vec<&Sensor> {
        let all = self.sensors.values();
        let mut found: Vec<_> = all.filter(|one| one.device == device.id).collect();
        found.sort_by_key(|sensor| sensor.number);
        found
    }

    /// In the order the database gives them.
    pub(crate) fn streams_of(&self, sensor: &Sensor) -> Vec<Stream> {
        let all = self.streams.values().filter(|one| one.sensor == sensor.id);
        let mut found: Vec<_> = all.cloned().collect();
        found.sort_by(|one, other| {
            let one = (one.name.as_str(), one.id.as_str());
            one.cmp(&(other.name.as_str(), other.id.as_str()))
        });
        found
    }
}

impl World {
    /// Whether [`World::home`] can answer for this kind.
    pub fn knows(kind: Kind) -> bool {
        matches!(
            kind,
            Kind::Server | Kind::Storage | Kind::Device | Kind::Sensor | Kind::Stream
        )
    }

    /// The server with this id, accepted or not.
    pub fn server(&self, id: &str) -> Option<&Server> {
        self.servers.get(id)
    }

    /// The server a thing belongs to, and everything else there.
    pub fn home(&self, kind: Kind, id: &str) -> Option<(&Server, &Part)> {
        let (server, part) = match kind {
            Kind::Server => self.parts.get_key_value(id)?,
            _ => self.parts.iter().find(|(_, part)| part.has(kind, id))?,
        };
        let part: &Part = part;
        Some((self.servers.get(server)?, part))
    }

    /// Every device of the installation, in no order.
    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        self.parts.values().flat_map(|part| part.devices.values())
    }

    /// Every camera that is on, at a device that is on, with its server. In no order.
    pub fn cameras(&self) -> impl Iterator<Item = (&Sensor, &Server)> {
        let homes = self.parts.iter();
        let homes = homes.filter_map(|(id, part)| Some((self.servers.get(id)?, part)));
        homes.flat_map(|(server, part)| {
            let is_used = move |sensor: &&Sensor| {
                let device = part.devices.get(sensor.device.as_str());
                sensor.is_on && device.is_some_and(|device| device.is_on)
            };
            let used = part.sensors.values().filter(is_used);
            used.map(move |sensor| (sensor, server))
        })
    }

    /// The site of a server and those above it.
    pub fn line(&self, server: &Server) -> Vec<SiteId> {
        let site = server.site.as_ref();
        site.map(|site| line(&self.sites, site)).unwrap_or_default()
    }

    /// Everything of a kind that lies at this site or below it.
    pub fn at(&self, kind: Kind, site: &SiteId) -> impl Iterator<Item = &String> {
        self.parts
            .iter()
            .filter(|(id, _)| {
                let server = self.servers.get(*id);
                server.is_some_and(|server| self.line(server).contains(site))
            })
            .flat_map(move |(id, part)| match kind {
                Kind::Server => vec![id],
                _ => part.ids(kind),
            })
    }
}
