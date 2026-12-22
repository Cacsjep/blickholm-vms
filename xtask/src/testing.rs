//! For tests only: a small tree of files in the folder for temporary files, removed at the end.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct TempTree {
    root: PathBuf,
}

impl TempTree {
    /// `name` must be different for every test: they run at the same time.
    pub fn new(name: &str) -> io::Result<Self> {
        let folder = format!("bh-xtask-{}-{name}", std::process::id());
        let root = std::env::temp_dir().join(folder);
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn write(&self, path: &str, text: &str) -> io::Result<()> {
        self.write_bytes(path, text.as_bytes())
    }

    pub fn write_bytes(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let file = self.root.join(path);
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(file, bytes)
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        // A folder that stays behind harms no test, and a panic here would hide the real failure.
        let _ = fs::remove_dir_all(&self.root);
    }
}
