//! The settings a service reads before it can reach the database, and where a service keeps its
//! files. It may use `bh-model`, `bh-log`, `serde`, `serde_json` and the standard library, and it
//! reads and writes files with plain blocking calls. It logs nothing: what goes wrong is returned.
//!
//! [`places`] says where the files of a service lie, [`load`] and [`save`] read and write its
//! settings file.

mod error;
mod file;
mod places;
mod settings;

pub use error::ConfigError;
pub use file::{load, save};
pub use places::{Places, places};
pub use settings::{Database, Management, Settings, default_port};
