//! The last configuration in a file beside the settings, so that this server records also when it
//! starts and the management server cannot be reached. The passwords in it are sealed with a key
//! that is a file of its own. Every call waits for the disk.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use bh_auth::SealKey;
use bh_model::change::{ConfigChange, Put, Revision};
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::DeviceId;
use bh_model::text::Secret;
use serde::{Deserialize, Serialize};

use super::{DevicePassword, Handed, World};
use crate::hex::{hex, unhex};

const FILE: &str = "configuration.json";
const KEY_FILE: &str = "devices.key";
/// Many times what the largest server has.
const LARGEST: u64 = 64 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Stored {
    /// The management server it is from. Another one has other cameras.
    management: Fingerprint,
    revision: Revision,
    things: Vec<Put>,
    /// Sealed, as hex digits, by the id of the device.
    passwords: BTreeMap<String, String>,
}

#[derive(Clone)]
pub(super) struct Kept {
    file: PathBuf,
    key: PathBuf,
}

impl Kept {
    pub(super) fn new(settings_file: &Path, data_folder: &Path) -> Self {
        Self {
            file: settings_file.with_file_name(FILE),
            key: data_folder.join(KEY_FILE),
        }
    }

    /// `None` when there is none, or only that of another management server. A password that
    /// does not open is left out: the camera then says that the sign-in failed.
    pub(super) fn read(&self, management: &Fingerprint) -> Result<Option<World>, ApiError> {
        let file = match File::open(&self.file) {
            Ok(file) => file,
            Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(why) => return Err(self.unreadable(&why.to_string())),
        };
        let mut bytes = Vec::new();
        file.take(LARGEST)
            .read_to_end(&mut bytes)
            .map_err(|why| self.unreadable(&why.to_string()))?;
        let stored: Stored =
            serde_json::from_slice(&bytes).map_err(|why| self.unreadable(&why.to_string()))?;
        if stored.management != *management {
            return Ok(None);
        }
        let mut passwords = Vec::new();
        if !stored.passwords.is_empty() {
            match SealKey::load_or_create(&self.key) {
                Ok(key) => passwords = opened(&key, &stored.passwords),
                Err(why) => bh_log::error!("{why}"),
            }
        }
        let mut world = World::default();
        world.take(Handed {
            change: ConfigChange {
                revision: stored.revision,
                full: true,
                put: stored.things,
                gone: Vec::new(),
            },
            passwords,
        });
        Ok(Some(world))
    }

    /// Written beside the old one and then exchanged, so a crash leaves one of both whole.
    pub(super) fn write(&self, management: &Fingerprint, world: &World) -> Result<(), ApiError> {
        let mut passwords = BTreeMap::new();
        if !world.passwords.is_empty() {
            let key = SealKey::load_or_create(&self.key).map_err(|why| why.api_error())?;
            for (device, password) in &world.passwords {
                let sealed = key.seal(device, password.reveal());
                let sealed = sealed.map_err(|why| why.api_error())?;
                passwords.insert(device.clone(), hex(&sealed));
            }
        }
        let stored = Stored {
            management: management.clone(),
            revision: world.revision,
            things: world.all(),
            passwords,
        };
        let failed = |why: String| self.unwritable(&why);
        let bytes = serde_json::to_vec(&stored).map_err(|why| failed(why.to_string()))?;
        exchange(&self.file, &bytes).map_err(|why| failed(why.to_string()))
    }

    /// This server belongs to nobody any more.
    pub(super) fn forget(&self) -> Result<(), ApiError> {
        match fs::remove_file(&self.file) {
            Err(why) if why.kind() != io::ErrorKind::NotFound => {
                Err(self.unwritable(&why.to_string()))
            }
            _ => Ok(()),
        }
    }

    fn unreadable(&self, reason: &str) -> ApiError {
        let path = self.file.display().to_string();
        let sentence = format!(
            "The last configuration in {path} could not be read ({reason}), so the cameras start \
             only once the management server answers: check that the management server runs."
        );
        ApiError::new("configuration.unreadable", sentence)
            .with("path", path)
            .with("reason", reason)
    }

    fn unwritable(&self, reason: &str) -> ApiError {
        let path = self.file.display().to_string();
        let sentence = format!(
            "The configuration could not be kept in {path} ({reason}), so after a restart the \
             cameras start only once the management server answers: check the rights of the \
             folder and the space on its disk."
        );
        ApiError::new("configuration.not_kept", sentence)
            .with("path", path)
            .with("reason", reason)
    }
}

fn opened(key: &SealKey, sealed: &BTreeMap<String, String>) -> Vec<DevicePassword> {
    let mut found = Vec::new();
    for (device, sealed) in sealed {
        let bytes = unhex(sealed).unwrap_or_default();
        match (DeviceId::parse(device), key.open(device, &bytes)) {
            (Ok(device), Ok(password)) => found.push(DevicePassword {
                device,
                password: Secret::new(password),
            }),
            (Ok(_), Err(why)) => bh_log::error!("The device {device}: {why}"),
            (Err(why), _) => bh_log::error!("{why}"),
        }
    }
    found
}

fn exchange(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let waiting = path.with_extension("new");
    let mut file = File::create(&waiting)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&waiting, path)
}

#[cfg(test)]
mod tests {
    use bh_node::testing::Folder;

    use super::*;
    use crate::testing::{PASSWORD, handed, puts};

    fn fingerprint(pair: &str) -> Fingerprint {
        Fingerprint::parse(&pair.repeat(32)).unwrap()
    }

    #[test]
    fn it_comes_back_with_its_passwords_and_only_for_the_same_server() {
        let folder = Folder::new();
        let places = folder.places();
        let kept = Kept::new(&places.settings_file, &places.data_folder);
        let ours = fingerprint("ab");
        assert_eq!(kept.read(&ours), Ok(None));

        let mut world = World::default();
        world.take(handed(5, true, puts()));
        kept.write(&ours, &world).unwrap();
        assert_eq!(kept.read(&ours).unwrap().unwrap(), world);
        assert_eq!(kept.read(&fingerprint("cd")), Ok(None));
        let text = fs::read_to_string(folder.0.join(FILE)).unwrap();
        assert!(!text.contains(PASSWORD));

        // Without the key the rest still counts.
        fs::remove_file(places.data_folder.join(KEY_FILE)).unwrap();
        let read = kept.read(&ours).unwrap().unwrap();
        assert!(read.passwords.is_empty() && read.devices.len() == 1);

        fs::write(folder.0.join(FILE), "{").unwrap();
        let why = kept.read(&ours).unwrap_err();
        assert_eq!(why.code, "configuration.unreadable");
        kept.forget().unwrap();
        kept.forget().unwrap();
        assert_eq!(kept.read(&ours), Ok(None));
    }
}
