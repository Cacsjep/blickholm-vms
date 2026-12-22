//! Size and form of the guide: `AGENTS.md`, `CLAUDE.md`, the topic files in `docs/agents/` and the
//! design files, `docs/architecture.md` and those in `docs/architecture/`, held to the topic rule.

use crate::finding::Finding;

const GUIDE_KB: usize = 20;
const TOPIC_KB: usize = 25;
const LAST_LINE: &str = "End of the guide.";
const IMPORT: &str = "@AGENTS.md";

/// The files that must be there.
pub const REQUIRED: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

/// What is wrong with the file when it is a part of the guide; nothing for any other file.
pub fn file(path: &str, text: &str) -> Vec<Finding> {
    let limit = match path {
        "CLAUDE.md" => return import(path, text).into_iter().collect(),
        "AGENTS.md" => GUIDE_KB,
        _ if is_topic(path) => TOPIC_KB,
        _ => return Vec::new(),
    };
    let mut findings = Vec::new();
    let bytes = text.len();
    if bytes > limit * 1024 {
        let text = format!(
            "The file has {bytes} bytes, the limit is {limit} KB ({} bytes). \
             Move detail to a topic file.",
            limit * 1024
        );
        findings.push(Finding::new(path, text));
    }
    if text.trim_end().lines().next_back() != Some(LAST_LINE) {
        let text = format!("The last line must be `{LAST_LINE}`, so that a reader sees it whole.");
        findings.push(Finding::new(path, text));
    }
    findings
}

/// A design file, or a file directly in `docs/agents/` except the generated one.
fn is_topic(path: &str) -> bool {
    let directly_in = |folder: &'static str| {
        path.strip_prefix(folder)
            .filter(|name: &&str| name.ends_with(".md") && !name.contains('/'))
    };
    path == "docs/architecture.md"
        || directly_in("docs/architecture/").is_some()
        || directly_in("docs/agents/").is_some_and(|name| name != "timing.md")
}

/// `CLAUDE.md` holds the import, blank lines and at most one comment.
fn import(path: &str, text: &str) -> Option<Finding> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let rest = match text.split_once("<!--") {
        None => text.to_owned(),
        Some((before, comment)) => match comment.split_once("-->") {
            Some((_, after)) => format!("{before}\n{after}"),
            None => return Some(Finding::new(path, "The comment is not closed with `-->`.")),
        },
    };
    let lines: Vec<&str> = rest
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    (lines != [IMPORT]).then(|| {
        let text = format!(
            "The file may hold only the line `{IMPORT}` and one comment. \
             Move everything else to AGENTS.md."
        );
        Finding::new(path, text)
    })
}

#[cfg(test)]
mod tests {
    use super::file;

    /// A text of exactly this size that ends as it must.
    fn guide(bytes: usize) -> String {
        let end = "\nEnd of the guide.\n";
        format!("{}{end}", "x".repeat(bytes - end.len()))
    }

    #[test]
    fn the_guide_may_have_20_kb() {
        assert!(file("AGENTS.md", &guide(20_480)).is_empty());
        assert_eq!(file("AGENTS.md", &guide(20_481)).len(), 1);
    }

    #[test]
    fn a_topic_may_have_25_kb() {
        assert!(file("docs/agents/page.md", &guide(25_600)).is_empty());
        assert_eq!(file("docs/agents/page.md", &guide(25_601)).len(), 1);
    }

    #[test]
    fn a_design_file_is_held_to_the_topic_rule() {
        for path in ["docs/architecture.md", "docs/architecture/model.md"] {
            assert!(file(path, &guide(25_600)).is_empty(), "{path}");
            assert_eq!(file(path, &guide(25_601)).len(), 1, "{path}");
            assert_eq!(file(path, "text\n").len(), 1, "{path}");
        }
    }

    #[test]
    fn the_last_line_is_fixed() {
        assert_eq!(file("AGENTS.md", "End of the guide.\nmore\n").len(), 1);
        assert_eq!(file("docs/agents/page.md", "text\n").len(), 1);
        assert!(file("AGENTS.md", "text\r\nEnd of the guide.\r\n\r\n").is_empty());
    }

    #[test]
    fn the_generated_file_and_other_files_are_free() {
        assert!(file("docs/agents/timing.md", &"x".repeat(30_000)).is_empty());
        assert!(file("README.md", "text").is_empty());
    }

    #[test]
    fn claude_md_holds_only_the_import() {
        assert!(file("CLAUDE.md", "@AGENTS.md\n").is_empty());
        assert!(file("CLAUDE.md", "<!-- why\nso -->\r\n\r\n@AGENTS.md\r\n").is_empty());
        for bad in [
            "",
            "@AGENTS.md\nmore\n",
            "<!-- @AGENTS.md -->\n",
            "<!-- open\n@AGENTS.md\n",
            "<!-- a -->\n<!-- b -->\n@AGENTS.md\n",
        ] {
            assert_eq!(file("CLAUDE.md", bad).len(), 1, "{bad}");
        }
    }
}
