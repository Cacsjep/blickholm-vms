//! `cargo xtask check`: reads the tree once and asks every rule.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use crate::finding::Finding;
use crate::rules::{characters, dependencies, guide, lang, secrets, sizes};
use crate::tree::{read_text, walk};
use crate::workspace;

pub fn run(root: &Path) -> Result<ExitCode, String> {
    let findings = findings(root);
    for finding in &findings {
        println!("{finding}");
    }
    match findings.len() {
        0 => {
            println!("All checks passed.");
            return Ok(ExitCode::SUCCESS);
        }
        1 => println!("1 finding."),
        count => println!("{count} findings."),
    }
    Ok(ExitCode::FAILURE)
}

/// Everything that breaks a rule, sorted by path.
fn findings(root: &Path) -> Vec<Finding> {
    let tree = walk(root);
    let mut findings = tree.problems;
    findings.extend(
        tree.files
            .iter()
            .chain(&tree.links)
            .filter_map(|path| secrets::file(path)),
    );

    let mut crate_lines: BTreeMap<String, usize> = BTreeMap::new();
    let mut languages: BTreeMap<String, String> = BTreeMap::new();
    for path in tree
        .files
        .iter()
        .filter(|path| characters::is_checked(path))
    {
        let text = match read_text(root, path) {
            Ok(text) => text,
            Err(finding) => {
                findings.push(finding);
                continue;
            }
        };
        findings.extend(characters::file(path, &text));
        findings.extend(guide::file(path, &text));
        if sizes::is_source(path) {
            findings.extend(sizes::file(path, &text));
        }
        if let Some(folder) = sizes::crate_of(path) {
            *crate_lines.entry(folder).or_default() += text.lines().count();
        }
        if lang::is_language_file(path) {
            languages.insert(path.clone(), text);
        }
    }
    findings.extend(sizes::crates(&crate_lines));
    findings.extend(lang::files(&languages));
    for name in guide::REQUIRED {
        if !tree.files.iter().any(|path| path == name) {
            findings.push(Finding::new(
                name,
                "The file is missing. The guide needs it.",
            ));
        }
    }

    let workspace = workspace::load(root);
    findings.extend(workspace.problems);
    findings.extend(dependencies::layers(&workspace.crates));
    findings.extend(dependencies::homes(&workspace.crates, &workspace.shared));
    if let Some(manifest) = &workspace.xtask {
        findings.extend(dependencies::xtask(manifest));
    }

    // A manifest is read as a text and as a manifest: what fails twice is said once.
    let mut seen = BTreeSet::new();
    findings.retain(|finding| seen.insert(finding.clone()));
    findings.sort_by(|a, b| a.path.cmp(&b.path));
    findings
}
