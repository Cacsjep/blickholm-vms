//! What the rules need to know of a `Cargo.toml`: name, layer and dependencies of a crate, and the
//! list of shared outside crates and the renames of the workspace.

use std::collections::{BTreeMap, BTreeSet};

use crate::toml::{Document, Value};

pub const HIGHEST_LAYER: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Normal,
    Build,
    Dev,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// The name of the package, also where the manifest gives it another one.
    pub package: String,
    pub kind: Kind,
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    pub name: Option<String>,
    /// `None` when it is missing or not a layer there is.
    pub layer: Option<u8>,
    pub dependencies: Vec<Dependency>,
}

struct Draft {
    key: String,
    kind: Kind,
    package: Option<String>,
    from_workspace: bool,
    line: usize,
}

/// `renames` are those of the workspace: a dependency with `workspace = true` takes its package
/// name from there.
pub fn manifest(document: &Document, renames: &BTreeMap<String, String>) -> Manifest {
    let name = match document.get(&["package", "name"]) {
        Some(Value::Text(name)) => Some(name.clone()),
        _ => None,
    };
    let layer = match document.get(&["package", "metadata", "bh", "layer"]) {
        Some(Value::Number(number)) => u8::try_from(*number)
            .ok()
            .filter(|layer| *layer <= HIGHEST_LAYER),
        _ => None,
    };
    Manifest {
        name,
        layer,
        dependencies: dependencies(document, renames),
    }
}

fn dependencies(document: &Document, renames: &BTreeMap<String, String>) -> Vec<Dependency> {
    let mut drafts: BTreeMap<Vec<String>, Draft> = BTreeMap::new();
    for leaf in &document.leaves {
        let Some((kind, offset)) = dependency_table(&leaf.path) else {
            continue;
        };
        let Some(key) = leaf.path.get(offset) else {
            continue;
        };
        let id = leaf.path.iter().take(offset + 1).cloned().collect();
        let draft = drafts.entry(id).or_insert_with(|| Draft {
            key: key.clone(),
            kind,
            package: None,
            from_workspace: false,
            line: leaf.line,
        });
        match (leaf.path.get(offset + 1..), &leaf.value) {
            (Some([field]), Value::Text(package)) if field == "package" => {
                draft.package = Some(package.clone());
            }
            (Some([field]), _) if field == "workspace" => draft.from_workspace = true,
            _ => {}
        }
    }
    drafts
        .into_values()
        .map(|draft| {
            let renamed = if draft.from_workspace {
                renames.get(&draft.key).cloned()
            } else {
                draft.package
            };
            Dependency {
                package: renamed.unwrap_or(draft.key),
                kind: draft.kind,
                line: draft.line,
            }
        })
        .collect()
}

/// The kind of a dependency table, and where in the path the name of the dependency stands.
fn dependency_table(path: &[String]) -> Option<(Kind, usize)> {
    let (table, offset) = match path {
        [target, _, table, ..] if target == "target" => (table, 3),
        [table, ..] => (table, 1),
        [] => return None,
    };
    let kind = match table.as_str() {
        "dependencies" => Kind::Normal,
        "build-dependencies" | "build_dependencies" => Kind::Build,
        "dev-dependencies" | "dev_dependencies" => Kind::Dev,
        _ => return None,
    };
    Some((kind, offset))
}

pub fn is_workspace(document: &Document) -> bool {
    document
        .leaves
        .iter()
        .any(|leaf| leaf.path.first().is_some_and(|first| first == "workspace"))
}

/// The outside crates that more than one crate may name. No list is an empty list.
pub fn shared(root: &Document) -> Result<BTreeSet<String>, String> {
    let wrong = "`shared` in [workspace.metadata.bh] must be a list of crate names in quotes.";
    let values = match root.get(&["workspace", "metadata", "bh", "shared"]) {
        None => return Ok(BTreeSet::new()),
        Some(Value::List(values)) => values,
        Some(_) => return Err(wrong.to_owned()),
    };
    values
        .iter()
        .map(|value| match value {
            Value::Text(name) => Ok(name.clone()),
            _ => Err(wrong.to_owned()),
        })
        .collect()
}

/// The dependencies in `[workspace.dependencies]` that are used under another name than their own.
pub fn workspace_renames(root: &Document) -> BTreeMap<String, String> {
    root.leaves
        .iter()
        .filter_map(|leaf| match (leaf.path.as_slice(), &leaf.value) {
            ([first, second, key, field], Value::Text(package))
                if first == "workspace" && second == "dependencies" && field == "package" =>
            {
                Some((key.clone(), package.clone()))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::{Kind, Manifest, is_workspace, manifest, shared, workspace_renames};
    use crate::toml::read;

    fn of(text: &str) -> Manifest {
        manifest(&read(text), &BTreeMap::new())
    }

    fn packages(text: &str) -> Vec<(String, Kind)> {
        of(text)
            .dependencies
            .into_iter()
            .map(|dependency| (dependency.package, dependency.kind))
            .collect()
    }

    #[test]
    fn name_and_layer_are_read() {
        let crate_ = of("[package]\nname = \"bh-db\"\n[package.metadata.bh]\nlayer = 1\n");
        assert_eq!(crate_.name.as_deref(), Some("bh-db"));
        assert_eq!(crate_.layer, Some(1));
    }

    #[test]
    fn the_highest_layer_is_4() {
        assert_eq!(of("[package.metadata.bh]\nlayer = 4\n").layer, Some(4));
    }

    #[test]
    fn a_layer_there_is_not_is_none() {
        for layer in ["5", "-1", "\"1\"", "1.0"] {
            let text = format!("[package.metadata.bh]\nlayer = {layer}\n");
            assert_eq!(of(&text).layer, None, "{layer}");
        }
    }

    #[test]
    fn every_way_to_write_a_dependency_counts_once() {
        for text in [
            "[dependencies]\nfoo = \"1\"\n",
            "[dependencies]\nfoo = { version = \"1\", default-features = false }\n",
            "[dependencies]\nfoo.version = \"1\"\nfoo.optional = true\n",
            "[dependencies.foo]\nversion = \"1\"\nfeatures = [\"a\"]\n",
            "[target.'cfg(windows)'.dependencies]\nfoo = \"1\"\n",
            "[target.'cfg(windows)'.dependencies.foo]\nversion = \"1\"\n",
            "[dependencies]\nother = { version = \"1\", package = \"foo\" }\n",
            "[dependencies.other]\nversion = \"1\"\npackage = \"foo\"\n",
        ] {
            let expected = vec![("foo".to_owned(), Kind::Normal)];
            assert_eq!(packages(text), expected, "{text}");
        }
    }

    #[test]
    fn build_and_dev_are_told_apart() {
        let text = "[build-dependencies]\na = \"1\"\n[dev-dependencies]\nb = \"1\"\n";
        let expected = vec![("a".to_owned(), Kind::Build), ("b".to_owned(), Kind::Dev)];
        assert_eq!(packages(text), expected);
    }

    #[test]
    fn a_rename_in_the_workspace_counts_under_the_package_name() {
        let root = read("[workspace.dependencies]\npg = { version = \"1\", package = \"sqlx\" }\n");
        let member = read("[dependencies]\npg.workspace = true\n");
        let read = manifest(&member, &workspace_renames(&root));
        let names: Vec<&str> = read
            .dependencies
            .iter()
            .map(|d| d.package.as_str())
            .collect();
        assert_eq!(names, vec!["sqlx"]);
    }

    #[test]
    fn the_shared_list_is_read_or_refused() {
        let list = read("[workspace.metadata.bh]\nshared = [\"serde\"]\n");
        assert_eq!(shared(&list), Ok(BTreeSet::from(["serde".to_owned()])));
        assert_eq!(shared(&read("[workspace]\n")), Ok(BTreeSet::new()));
        assert!(shared(&read("[workspace.metadata.bh]\nshared = \"serde\"\n")).is_err());
        assert!(shared(&read("[workspace.metadata.bh]\nshared = [1]\n")).is_err());
    }

    #[test]
    fn a_member_is_not_the_workspace() {
        assert!(is_workspace(&read("[workspace]\nmembers = []\n")));
        assert!(!is_workspace(&read(
            "[package]\nversion.workspace = true\n[lints]\nworkspace = true\n"
        )));
    }
}
