//! Reading the disk: every file of the repository, and the text of one.

use std::fs;
use std::path::Path;

use crate::finding::Finding;

/// Folders that are made by tools and never looked into.
const SKIPPED: [&str; 3] = ["target", "node_modules", ".git"];
const MAX_DEPTH: usize = 32;

/// Paths are relative to the root, with `/`, and sorted.
#[derive(Debug, Default)]
pub struct Tree {
    pub files: Vec<String>,
    /// Symbolic links are named, but not followed.
    pub links: Vec<String>,
    pub problems: Vec<Finding>,
}

pub fn walk(root: &Path) -> Tree {
    let mut tree = Tree::default();
    visit(root, "", 0, &mut tree);
    tree.files.sort();
    tree.links.sort();
    tree
}

fn visit(folder: &Path, prefix: &str, depth: usize, tree: &mut Tree) {
    let here = if prefix.is_empty() { "." } else { prefix };
    if depth > MAX_DEPTH {
        let text = format!("The folder is more than {MAX_DEPTH} levels deep and was not checked.");
        tree.problems.push(Finding::new(here, text));
        return;
    }
    let unreadable = |error: std::io::Error| {
        Finding::new(here, format!("The folder could not be read: {error}."))
    };
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            tree.problems.push(unreadable(error));
            return;
        }
    };
    for entry in entries {
        let found = entry.and_then(|entry| Ok((entry.file_type()?, entry)));
        let (kind, entry) = match found {
            Ok(found) => found,
            Err(error) => {
                tree.problems.push(unreadable(error));
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if kind.is_symlink() {
            tree.links.push(path);
        } else if !kind.is_dir() {
            tree.files.push(path);
        } else if !SKIPPED.contains(&name.as_str()) {
            visit(&entry.path(), &path, depth + 1, tree);
        }
    }
}

pub fn read_text(root: &Path, path: &str) -> Result<String, Finding> {
    let bytes = fs::read(root.join(path))
        .map_err(|error| Finding::new(path, format!("The file could not be read: {error}.")))?;
    String::from_utf8(bytes)
        .map_err(|_| Finding::new(path, "The file is not UTF-8 text. Save it as UTF-8."))
}

/// What stands after the last dot of the file name, in small letters: `env` for `.env`.
pub fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (_, extension) = name.rsplit_once('.')?;
    Some(extension.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::{extension, read_text, walk};
    use crate::testing::TempTree;

    #[test]
    fn made_folders_are_skipped_at_any_depth() -> std::io::Result<()> {
        let tree = TempTree::new("walk")?;
        tree.write("b.rs", "")?;
        tree.write("a/c.rs", "")?;
        tree.write("a/target/d.rs", "")?;
        tree.write("web/node_modules/e.js", "")?;
        tree.write(".git/config", "")?;
        let found = walk(tree.root());
        assert_eq!(found.files, vec!["a/c.rs", "b.rs"]);
        assert!(found.problems.is_empty());
        Ok(())
    }

    #[test]
    fn a_file_that_is_not_text_is_a_finding() -> std::io::Result<()> {
        let tree = TempTree::new("not-text")?;
        tree.write_bytes("a.md", &[0xFF, 0xFE, 0x41])?;
        assert!(read_text(tree.root(), "a.md").is_err());
        assert!(read_text(tree.root(), "missing.md").is_err());
        Ok(())
    }

    #[test]
    fn the_extension_is_that_of_the_file_name() {
        assert_eq!(extension("a.b/c.RS").as_deref(), Some("rs"));
        assert_eq!(extension("web/.env").as_deref(), Some("env"));
        assert_eq!(extension("a.b/c"), None);
    }
}
