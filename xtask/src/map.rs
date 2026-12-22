//! `cargo xtask map`: every crate and the first paragraph of its head comment.

use std::path::Path;
use std::process::ExitCode;

use crate::tree::read_text;
use crate::workspace;

struct Entry {
    name: String,
    layer: Option<u8>,
    purpose: Vec<String>,
}

pub fn run(root: &Path) -> Result<ExitCode, String> {
    let workspace = workspace::load(root);
    for problem in &workspace.problems {
        eprintln!("{problem}");
    }
    let mut entries = Vec::new();
    for member in &workspace.crates {
        let purpose = match &member.source {
            Some(path) => {
                let source = read_text(root, path).map_err(|finding| finding.to_string())?;
                first_paragraph(&source)
            }
            None => Vec::new(),
        };
        entries.push(Entry {
            name: member.label().to_owned(),
            layer: member.manifest.layer,
            purpose,
        });
    }
    if entries.is_empty() {
        println!("There is no crate in crates/ yet.");
    } else {
        print!("{}", render(entries));
    }
    Ok(ExitCode::SUCCESS)
}

/// The `//!` lines at the top of a file, up to the first empty one.
fn first_paragraph(source: &str) -> Vec<String> {
    source
        .strip_prefix('\u{FEFF}')
        .unwrap_or(source)
        .lines()
        .map(str::trim)
        .skip_while(|line| line.is_empty())
        .map_while(|line| line.strip_prefix("//!"))
        .map(str::trim)
        .take_while(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Sorted by layer, then name; a crate without a valid layer comes last.
fn render(mut entries: Vec<Entry>) -> String {
    entries.sort_by_key(|entry| (entry.layer.unwrap_or(u8::MAX), entry.name.clone()));
    let blocks: Vec<String> = entries.iter().map(block).collect();
    blocks.join("\n")
}

fn block(entry: &Entry) -> String {
    let layer = match entry.layer {
        Some(layer) => layer.to_string(),
        None => "?".to_owned(),
    };
    let mut text = format!("{}  (layer {layer})\n", entry.name);
    if entry.purpose.is_empty() {
        text.push_str("    no head comment\n");
    }
    for line in &entry.purpose {
        text.push_str("    ");
        text.push_str(line);
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{Entry, first_paragraph, render};

    #[test]
    fn the_first_paragraph_ends_at_an_empty_comment_line() {
        let source = "//! One.\r\n//! Two.\r\n//!\r\n//! Three.\r\n";
        assert_eq!(first_paragraph(source), vec!["One.", "Two."]);
        assert_eq!(first_paragraph("//! One.\nuse a;\n//! x\n"), vec!["One."]);
    }

    #[test]
    fn code_first_is_no_head_comment() {
        assert!(first_paragraph("use a;\n//! Late.\n").is_empty());
        assert!(first_paragraph("// Not one.\n").is_empty());
        assert!(first_paragraph("").is_empty());
    }

    #[test]
    fn blocks_are_sorted_by_layer_then_name() {
        let entry = |name: &str, layer, purpose: &[&str]| Entry {
            name: name.to_owned(),
            layer,
            purpose: purpose.iter().map(|line| (*line).to_owned()).collect(),
        };
        let text = render(vec![
            entry("bh-new", None, &[]),
            entry("bh-tls", Some(1), &["Certificates."]),
            entry("bh-db", Some(1), &["Postgres:", "queries."]),
            entry("bh-model", Some(0), &["The model."]),
        ]);
        let expected = "\
bh-model  (layer 0)
    The model.

bh-db  (layer 1)
    Postgres:
    queries.

bh-tls  (layer 1)
    Certificates.

bh-new  (layer ?)
    no head comment
";
        assert_eq!(text, expected);
    }
}
