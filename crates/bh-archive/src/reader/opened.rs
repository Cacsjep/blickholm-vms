//! The segment a reader has open.

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

use bh_media::{StreamConfig, UtcMicros};
use bh_mp4::Entry;

use crate::error::ArchiveError;
use crate::place::StreamKey;
use crate::segment::{Source, file_header, file_index};
use crate::storage::Storage;

pub(super) struct Opened {
    /// Holding it keeps the file from being deleted.
    pub source: Source,
    pub path: PathBuf,
    pub file: File,
    pub entries: Vec<Entry>,
    /// Read when it is first wanted: a file just begun has none yet.
    config: Option<Arc<StreamConfig>>,
}

impl Opened {
    pub fn open(
        storage: &Storage,
        stream: &StreamKey,
        source: Source,
    ) -> Result<Self, ArchiveError> {
        let path = source.place().path(storage.root(), stream);
        let file = File::open(&path).map_err(ArchiveError::disk(&path))?;
        let entries = match &source {
            Source::Live(live) => live.entries().clone(),
            Source::Closed(segment) => file_index(&file, &path, segment.index_at, segment.size)?.0,
        };
        Ok(Self {
            source,
            path,
            file,
            entries,
            config: None,
        })
    }

    /// Time 0 in the file.
    pub fn start(&self) -> UtcMicros {
        self.source.place().start
    }

    /// The set-up of the decoder: `known` when it is the same.
    pub fn config(
        &mut self,
        known: Option<&Arc<StreamConfig>>,
    ) -> Result<Arc<StreamConfig>, ArchiveError> {
        if let Some(config) = &self.config {
            return Ok(config.clone());
        }
        let (read, _, _) = file_header(&self.file, &self.path)?;
        let config = match known {
            Some(known) if **known == read => known.clone(),
            _ => Arc::new(read),
        };
        self.config = Some(config.clone());
        Ok(config)
    }

    /// Takes over what the writer added since.
    pub fn refresh(&mut self) {
        if let Source::Live(live) = &self.source {
            let entries = live.entries();
            let known = self.entries.len();
            self.entries.extend(entries.iter().skip(known).cloned());
        }
    }
}
