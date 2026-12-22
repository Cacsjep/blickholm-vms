//! Which crate may name which: the layers, and one home for every heavy outside crate.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use crate::finding::Finding;
use crate::manifest::{Dependency, HIGHEST_LAYER, Kind, Manifest};
use crate::workspace::Member;

/// Every crate of ours, and no other, has a name that starts so.
const OURS: &str = "bh-";

/// What a crate is built from. The dependencies of its tests are free.
fn built_from(manifest: &Manifest) -> impl Iterator<Item = &Dependency> {
    manifest
        .dependencies
        .iter()
        .filter(|dependency| dependency.kind != Kind::Dev)
}

pub fn layers(crates: &[Member]) -> Vec<Finding> {
    let known: BTreeMap<&str, Option<u8>> = crates
        .iter()
        .map(|member| (member.label(), member.manifest.layer))
        .collect();
    let mut findings = Vec::new();
    for member in crates {
        let path = member.manifest_path();
        if !member.label().starts_with(OURS) {
            let text = format!("The `name` in [package] must start with `{OURS}`.");
            findings.push(Finding::new(path.as_str(), text));
        }
        let Some(layer) = member.manifest.layer else {
            let text = format!(
                "[package.metadata.bh] must hold `layer = <n>` with a number from 0 to \
                 {HIGHEST_LAYER}."
            );
            findings.push(Finding::new(path.as_str(), text));
            continue;
        };
        for dependency in built_from(&member.manifest) {
            let other = dependency.package.as_str();
            if !other.starts_with(OURS) {
                continue;
            }
            let reason = match known.get(other) {
                None => Some("there is no such crate in crates/".to_owned()),
                Some(other_layer) => refusal(member.label(), layer, other, *other_layer),
            };
            if let Some(reason) = reason {
                let text = format!("Line {} names `{other}`: {reason}.", dependency.line);
                findings.push(Finding::new(path.as_str(), text));
            }
        }
    }
    findings
}

/// Why the crate `own` may not name `other`; `None` when it may. A crate without a valid layer has
/// a finding of its own, so nothing is said about it here.
fn refusal(own: &str, layer: u8, other: &str, other_layer: Option<u8>) -> Option<String> {
    if own == "bh-model" {
        return Some(format!("`{own}` may name no crate of ours"));
    }
    if layer == 0 {
        return (other != "bh-model")
            .then(|| format!("of our crates, `{own}` in layer 0 may name only `bh-model`"));
    }
    let other_layer = other_layer?;
    if layer == 1 {
        return (other_layer != 0 && other != "bh-log").then(|| {
            format!("of our crates, `{own}` in layer 1 may name only those of layer 0 and `bh-log`")
        });
    }
    (other_layer >= layer).then(|| {
        format!(
            "it is in layer {other_layer}, and a crate of layer {layer} may name only lower ones"
        )
    })
}

/// An outside crate that several of our crates name, without being in the list of shared ones.
pub fn homes(crates: &[Member], shared: &BTreeSet<String>) -> Vec<Finding> {
    // Outside crate, then the manifest that names it, then the line there.
    let mut homes: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
    for member in crates {
        for dependency in built_from(&member.manifest) {
            let package = dependency.package.as_str();
            if !package.starts_with(OURS) && !shared.contains(package) {
                homes
                    .entry(package)
                    .or_default()
                    .entry(member.manifest_path())
                    .or_insert(dependency.line);
            }
        }
    }
    let mut findings = Vec::new();
    for (package, users) in homes {
        if users.len() < 2 {
            continue;
        }
        for (path, line) in &users {
            let others: Vec<&str> = users
                .keys()
                .filter(|other| *other != path)
                .map(String::as_str)
                .collect();
            let text = format!(
                "Line {line} names `{package}`, which {} names too. \
                 An outside crate lives in one crate of ours.",
                others.join(" and ")
            );
            findings.push(Finding::new(path.as_str(), text));
        }
    }
    findings
}

/// `xtask` has no dependency of any kind.
pub fn xtask(manifest: &Manifest) -> Vec<Finding> {
    manifest
        .dependencies
        .iter()
        .map(|dependency| {
            let text = format!(
                "Line {} names `{}`: xtask uses the standard library only.",
                dependency.line, dependency.package
            );
            Finding::new("xtask/Cargo.toml", text)
        })
        .collect()
}
