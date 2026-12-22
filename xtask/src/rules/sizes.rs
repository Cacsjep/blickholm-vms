//! How long a source file and a crate may be.

use std::collections::BTreeMap;

use crate::finding::Finding;
use crate::tree::extension;

const FILE_LINES: usize = 500;
const CRATE_LINES: usize = 6000;

/// Our own source files: not those of the UI kit or of others in `web/`.
pub fn is_source(path: &str) -> bool {
    let ours = ["crates/", "xtask/", "web/", "tools/"]
        .iter()
        .any(|folder| path.starts_with(folder));
    ours && !is_foreign(path)
        && matches!(
            extension(path).as_deref(),
            Some("rs" | "js" | "mjs" | "css")
        )
}

/// The one place that says what is not ours: `web/kit/` is a copy of an outside UI kit and
/// `web/vendor/` holds code of others. Neither is ever changed here, so no rule about our own
/// source (line budget, characters) is asked of them.
pub fn is_foreign(path: &str) -> bool {
    path.starts_with("web/kit/") || path.starts_with("web/vendor/")
}

pub fn file(path: &str, text: &str) -> Option<Finding> {
    let lines = text.lines().count();
    (lines > FILE_LINES).then(|| {
        let text = format!("The file has {lines} lines, the limit is {FILE_LINES}. Split it.");
        Finding::new(path, text)
    })
}

/// `crates/<name>` for a Rust file inside a crate.
pub fn crate_of(path: &str) -> Option<String> {
    if extension(path).as_deref() != Some("rs") {
        return None;
    }
    let (name, _) = path.strip_prefix("crates/")?.split_once('/')?;
    Some(format!("crates/{name}"))
}

/// `lines` holds the lines of Rust of every crate, by its folder.
pub fn crates(lines: &BTreeMap<String, usize>) -> Vec<Finding> {
    lines
        .iter()
        .filter(|(_, lines)| **lines > CRATE_LINES)
        .map(|(folder, lines)| {
            let text = format!(
                "The crate has {lines} lines of Rust, the limit is {CRATE_LINES}. Split it."
            );
            Finding::new(folder.as_str(), text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{crate_of, crates, file, is_source};

    #[test]
    fn a_file_may_have_500_lines_and_no_more() {
        assert_eq!(file("xtask/a.rs", &"x\n".repeat(500)), None);
        assert!(file("xtask/a.rs", &"x\n".repeat(501)).is_some());
    }

    #[test]
    fn a_crate_may_have_6000_lines_and_no_more() {
        let lines = BTreeMap::from([
            ("crates/bh-a".to_owned(), 6000),
            ("crates/bh-b".to_owned(), 6001),
        ]);
        let found = crates(&lines);
        let paths: Vec<&str> = found.iter().map(|finding| finding.path.as_str()).collect();
        assert_eq!(paths, vec!["crates/bh-b"]);
    }

    #[test]
    fn only_our_own_source_counts() {
        assert!(is_source("crates/bh-a/src/lib.rs"));
        assert!(is_source("web/app/page.js"));
        assert!(is_source("web/app/page.css"));
        assert!(is_source("tools/e2e/run.mjs"));
        assert!(!is_source("web/kit/kit.js"));
        assert!(!is_source("web/kit/elements/long.css"));
        assert!(!is_source("web/vendor/other.js"));
        assert!(!is_source("web/vendor/other.mjs"));
        assert!(!is_source("installer/build.js"));
        assert!(!is_source("crates/bh-a/README.md"));
    }

    #[test]
    fn tests_belong_to_their_crate() {
        let expected = Some("crates/bh-a".to_owned());
        assert_eq!(crate_of("crates/bh-a/tests/all.rs"), expected);
        assert_eq!(crate_of("crates/bh-a/Cargo.toml"), None);
        assert_eq!(crate_of("xtask/src/main.rs"), None);
    }
}
