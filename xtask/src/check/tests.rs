use std::io;

use super::findings;
use crate::testing::TempTree;

/// A small repository that breaks no rule.
fn clean(name: &str) -> io::Result<TempTree> {
    let tree = TempTree::new(name)?;
    tree.write(
        "Cargo.toml",
        "[workspace]\n[workspace.metadata.bh]\nshared = [\"serde\"]\n",
    )?;
    tree.write("AGENTS.md", "# Guide\n\nEnd of the guide.\n")?;
    tree.write("CLAUDE.md", "@AGENTS.md\n")?;
    tree.write("xtask/Cargo.toml", "[package]\nname = \"xtask\"\n")?;
    write_crate(&tree, "bh-model", 0, "serde = \"1\"")?;
    write_crate(&tree, "bh-log", 1, "serde = \"1\"\nbh-model.path = \"x\"")?;
    Ok(tree)
}

fn write_crate(tree: &TempTree, name: &str, layer: u8, dependencies: &str) -> io::Result<()> {
    let manifest = format!(
        "[package]\nname = \"{name}\"\n[package.metadata.bh]\nlayer = {layer}\n\
         [dependencies]\n{dependencies}\n"
    );
    tree.write(&format!("crates/{name}/Cargo.toml"), &manifest)?;
    tree.write(&format!("crates/{name}/src/lib.rs"), "//! A crate.\n")
}

fn paths(tree: &TempTree) -> Vec<String> {
    findings(tree.root())
        .into_iter()
        .map(|finding| finding.path)
        .collect()
}

#[test]
fn a_clean_tree_has_no_finding() -> io::Result<()> {
    let tree = clean("check-clean")?;
    assert_eq!(paths(&tree), Vec::<String>::new());
    Ok(())
}

#[test]
fn every_rule_is_asked() -> io::Result<()> {
    let tree = clean("check-all")?;
    // Sizes of a file and of a crate, tests included.
    tree.write("web/long.js", &"x\n".repeat(501))?;
    for number in 0..13 {
        let path = format!("crates/bh-log/tests/t{number}.rs");
        tree.write(&path, &"\n".repeat(480))?;
    }
    // Guide, hidden characters, secrets.
    tree.write("CLAUDE.md", "text\n")?;
    tree.write("docs/agents/page.md", "no end\n")?;
    tree.write("installer/build.sh", "a\u{200B}\n")?;
    tree.write("web/kit/server.pem", "")?;
    // Layers, one home, xtask.
    write_crate(&tree, "bh-db", 1, "rustls = \"1\"")?;
    write_crate(&tree, "bh-model", 0, "rustls = \"1\"\nbh-log.path = \"x\"")?;
    tree.write(
        "xtask/Cargo.toml",
        "[package]\nname = \"xtask\"\n[dependencies]\nserde = \"1\"\n",
    )?;
    let expected = vec![
        "CLAUDE.md",
        "crates/bh-db/Cargo.toml",
        "crates/bh-log",
        "crates/bh-model/Cargo.toml",
        "crates/bh-model/Cargo.toml",
        "docs/agents/page.md",
        "installer/build.sh",
        "web/kit/server.pem",
        "web/long.js",
        "xtask/Cargo.toml",
    ];
    assert_eq!(paths(&tree), expected);
    Ok(())
}

#[test]
fn a_missing_guide_is_found() -> io::Result<()> {
    let tree = TempTree::new("check-no-guide")?;
    tree.write("Cargo.toml", "[workspace]\n")?;
    assert_eq!(paths(&tree), vec!["AGENTS.md", "CLAUDE.md"]);
    Ok(())
}

#[test]
fn a_manifest_that_is_not_text_is_said_once() -> io::Result<()> {
    let tree = clean("check-not-text")?;
    tree.write_bytes("crates/bh-log/Cargo.toml", &[0xFF, 0xFE])?;
    assert_eq!(paths(&tree), vec!["crates/bh-log/Cargo.toml"]);
    Ok(())
}

#[test]
fn language_files_are_compared() -> io::Result<()> {
    let tree = clean("check-lang")?;
    tree.write("web/lang/en.json", "{\"a\": \"A\"}\n")?;
    tree.write("web/lang/de.json", "{}\n")?;
    assert_eq!(paths(&tree), vec!["web/lang/de.json"]);
    Ok(())
}
