//! The workspace as it is on disk: where its root is, and its crates with their manifests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::finding::Finding;
use crate::manifest::{self, Manifest};
use crate::toml::{self, Document};
use crate::tree::read_text;

/// One crate of `crates/`.
#[derive(Debug, Clone, Default)]
pub struct Member {
    /// `crates/<name>`
    pub folder: String,
    pub manifest: Manifest,
    /// `src/lib.rs`, or `src/main.rs` when there is no lib, relative to the root.
    pub source: Option<String>,
}

impl Member {
    /// The name of the package, or the folder while it has none.
    pub fn label(&self) -> &str {
        self.manifest.name.as_deref().unwrap_or(&self.folder)
    }

    pub fn manifest_path(&self) -> String {
        format!("{}/Cargo.toml", self.folder)
    }
}

#[derive(Debug, Default)]
pub struct Workspace {
    /// The outside crates that more than one crate may name.
    pub shared: BTreeSet<String>,
    /// Sorted by folder.
    pub crates: Vec<Member>,
    pub xtask: Option<Manifest>,
    /// What could not be read.
    pub problems: Vec<Finding>,
}

/// Walks up from the current folder to the `Cargo.toml` with `[workspace]`.
pub fn find_root() -> Result<PathBuf, String> {
    let start = std::env::current_dir()
        .map_err(|error| format!("The current folder could not be read: {error}."))?;
    root_above(&start)
}

fn root_above(start: &Path) -> Result<PathBuf, String> {
    for folder in start.ancestors() {
        let path = folder.join("Cargo.toml");
        match fs::read_to_string(&path) {
            Ok(text) if manifest::is_workspace(&toml::read(&text)) => {
                return Ok(folder.to_path_buf());
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{} could not be read: {error}.", path.display())),
        }
    }
    Err("There is no Cargo.toml with [workspace] here or above. \
         Start xtask inside the repository."
        .to_owned())
}

pub fn load(root: &Path) -> Workspace {
    let mut workspace = Workspace::default();
    let problems = &mut workspace.problems;

    let mut renames = BTreeMap::new();
    if let Some(document) = read_manifest(root, "Cargo.toml", problems) {
        renames = manifest::workspace_renames(&document);
        match manifest::shared(&document) {
            Ok(shared) => workspace.shared = shared,
            Err(text) => problems.push(Finding::new("Cargo.toml", text)),
        }
    }
    for folder in crate_folders(root, problems) {
        let path = format!("{folder}/Cargo.toml");
        if !is_file(root, &path) {
            let text = "The folder has no Cargo.toml. Give it one, or remove the folder.";
            problems.push(Finding::new(folder, text));
            continue;
        }
        let Some(document) = read_manifest(root, &path, problems) else {
            continue;
        };
        let source = ["src/lib.rs", "src/main.rs"]
            .iter()
            .map(|name| format!("{folder}/{name}"))
            .find(|path| is_file(root, path));
        workspace.crates.push(Member {
            manifest: manifest::manifest(&document, &renames),
            folder,
            source,
        });
    }
    if is_file(root, "xtask/Cargo.toml") {
        workspace.xtask = read_manifest(root, "xtask/Cargo.toml", problems)
            .map(|document| manifest::manifest(&document, &renames));
    }
    workspace
}

/// Reads a manifest; what the reader does not understand goes to the problems, with its line.
fn read_manifest(root: &Path, path: &str, problems: &mut Vec<Finding>) -> Option<Document> {
    match read_text(root, path) {
        Ok(text) => {
            let document = toml::read(&text);
            problems.extend(document.problems.iter().map(|problem| {
                let text = format!("Line {} cannot be read: {}.", problem.line, problem.text);
                Finding::new(path, text)
            }));
            Some(document)
        }
        Err(finding) => {
            problems.push(finding);
            None
        }
    }
}

/// The folders in `crates/`, sorted. No `crates/` is no crate.
fn crate_folders(root: &Path, problems: &mut Vec<Finding>) -> Vec<String> {
    let mut folders = Vec::new();
    let unreadable = |error: std::io::Error| {
        Finding::new("crates", format!("The folder could not be read: {error}."))
    };
    let entries = match fs::read_dir(root.join("crates")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return folders,
        Err(error) => {
            problems.push(unreadable(error));
            return folders;
        }
    };
    for entry in entries {
        match entry.and_then(|entry| Ok((entry.file_type()?, entry))) {
            Ok((kind, entry)) if kind.is_dir() => {
                folders.push(format!("crates/{}", entry.file_name().to_string_lossy()));
            }
            Ok(_) => {}
            Err(error) => problems.push(unreadable(error)),
        }
    }
    folders.sort();
    folders
}

fn is_file(root: &Path, path: &str) -> bool {
    fs::symlink_metadata(root.join(path)).is_ok_and(|data| data.is_file())
}

#[cfg(test)]
mod tests {
    use super::{load, root_above};
    use crate::testing::TempTree;

    #[test]
    fn the_root_is_found_from_a_folder_below() -> std::io::Result<()> {
        let tree = TempTree::new("root")?;
        tree.write("Cargo.toml", "[workspace]\nmembers = []\n")?;
        tree.write("crates/bh-a/Cargo.toml", "[package]\nname = \"bh-a\"\n")?;
        tree.write("crates/bh-a/src/lib.rs", "")?;
        let below = tree.root().join("crates/bh-a/src");
        assert_eq!(root_above(&below), Ok(tree.root().to_path_buf()));
        Ok(())
    }

    #[test]
    fn crates_are_loaded_with_their_source() -> std::io::Result<()> {
        let tree = TempTree::new("load")?;
        tree.write("Cargo.toml", "[workspace]\n")?;
        tree.write("crates/bh-b/Cargo.toml", "[package]\nname = \"bh-b\"\n")?;
        tree.write("crates/bh-b/src/main.rs", "")?;
        tree.write("crates/bh-a/Cargo.toml", "[package]\nname = \"bh-a\"\n")?;
        tree.write("crates/bh-a/src/main.rs", "")?;
        tree.write("crates/bh-a/src/lib.rs", "")?;
        tree.write("crates/empty/notes.txt", "")?;
        let workspace = load(tree.root());
        let sources: Vec<Option<&str>> = workspace
            .crates
            .iter()
            .map(|member| member.source.as_deref())
            .collect();
        let expected = vec![
            Some("crates/bh-a/src/lib.rs"),
            Some("crates/bh-b/src/main.rs"),
        ];
        assert_eq!(sources, expected);
        let problems: Vec<&str> = workspace.problems.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(problems, vec!["crates/empty"]);
        Ok(())
    }

    #[test]
    fn a_line_that_cannot_be_read_is_a_problem() -> std::io::Result<()> {
        let tree = TempTree::new("bad-line")?;
        tree.write("Cargo.toml", "[workspace]\nmembers = nonsense\n")?;
        let problems = load(tree.root()).problems;
        assert_eq!(problems.len(), 1);
        assert!(problems.iter().all(|p| p.text.starts_with("Line 2 ")));
        Ok(())
    }
}
