//! Where a recording server keeps its recordings, and for how long.

use serde::{Deserialize, Serialize};

use crate::id::{ServerId, StorageId};
use crate::name::DisplayName;
use crate::number::{Days, Gigabytes};
use crate::text::StoragePath;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Storage {
    pub id: StorageId,
    pub server: ServerId,
    pub name: DisplayName,
    pub path: StoragePath,
    pub keep: Keep,
    /// Space on the disk that is left free.
    pub reserve_gb: Gigabytes,
    /// The one for cameras for which nobody chose a storage. Each server has exactly one.
    pub is_default: bool,
}

/// Whichever is reached first ends a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keep {
    /// A rule may name its own days, longer or shorter.
    pub days: Days,
    /// The size all recordings here may have. `None`: until the reserve is reached.
    pub limit_gb: Option<Gigabytes>,
}
