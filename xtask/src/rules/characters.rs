//! Characters that hide something from the reader of a text, and the em dash.

use crate::finding::Finding;
use crate::rules::sizes::{is_foreign, is_source};
use crate::tree::extension;

const EM_DASH: char = '\u{2014}';

/// Whether the file is a text of ours that is read at all.
pub fn is_checked(path: &str) -> bool {
    let text = matches!(
        extension(path).as_deref(),
        Some("toml" | "md" | "yml" | "yaml" | "html" | "json" | "wxs" | "ps1" | "sh")
    );
    is_source(path) || (text && !is_foreign(path))
}

/// One finding for each line and character, however often it stands there.
pub fn file(path: &str, text: &str) -> Vec<Finding> {
    let dash_allowed = is_owners_document(path);
    // As the first character of a file U+FEFF marks the encoding and hides nothing.
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut findings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let mut seen = Vec::new();
        for c in line.chars() {
            let Some(what) = name(c) else { continue };
            if seen.contains(&c) || (c == EM_DASH && dash_allowed) {
                continue;
            }
            seen.push(c);
            let number = index + 1;
            let text = format!("Line {number} holds U+{:04X}, {what}.", u32::from(c));
            findings.push(Finding::new(path, text));
        }
    }
    findings
}

fn name(c: char) -> Option<&'static str> {
    match c {
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {
            Some("which changes the direction of the text unseen: remove it")
        }
        '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' => {
            Some("which has no width and is not seen: remove it")
        }
        EM_DASH => Some("the em dash: write a comma, a colon or two sentences"),
        _ => None,
    }
}

/// The Markdown files in the root are the owner's own, except the guide.
fn is_owners_document(path: &str) -> bool {
    !path.contains('/') && path != "AGENTS.md" && extension(path).as_deref() == Some("md")
}

#[cfg(test)]
mod tests {
    use super::{EM_DASH, file, is_checked};

    #[test]
    fn hidden_characters_are_found_with_line_and_code() {
        let hidden = [
            '\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}', '\u{200B}', '\u{200D}', '\u{2060}',
            '\u{FEFF}',
        ];
        for c in hidden {
            let found = file("crates/bh-a/src/lib.rs", &format!("one\ntwo {c}{c}\n"));
            assert_eq!(found.len(), 1);
            let start = format!("Line 2 holds U+{:04X},", u32::from(c));
            assert!(found.iter().all(|finding| finding.text.starts_with(&start)));
        }
    }

    #[test]
    fn the_mark_is_allowed_only_at_the_start() {
        assert!(file("a.ps1", "\u{FEFF}text\n").is_empty());
        assert_eq!(file("a.ps1", "\u{FEFF}\u{FEFF}text\n").len(), 1);
    }

    #[test]
    fn the_em_dash_is_the_owners_alone() {
        let text = format!("a {EM_DASH} b\n");
        assert_eq!(file("AGENTS.md", &text).len(), 1);
        assert_eq!(file("docs/agents/page.md", &text).len(), 1);
        assert_eq!(file("Cargo.toml", &text).len(), 1);
        assert!(file("Konzept.md", &text).is_empty());
        assert_eq!(file("Konzept.md", "a\u{200B}\n").len(), 1);
    }

    #[test]
    fn ordinary_letters_are_free() {
        assert!(file("web/a.js", "\u{E4}\u{F6}\u{FC} \u{2013} \u{20AC}\n").is_empty());
    }

    #[test]
    fn the_kit_and_other_kinds_of_files_are_not_read() {
        assert!(is_checked("installer/build.ps1"));
        assert!(is_checked(".github/workflows/ci.yml"));
        assert!(is_checked("crates/bh-a/src/lib.rs"));
        assert!(!is_checked("web/kit/readme.md"));
        assert!(!is_checked("web/vendor/a.js"));
        assert!(!is_checked("web/brand/logo.svg"));
    }
}
