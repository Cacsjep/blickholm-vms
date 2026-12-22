//! The language files `web/lang/*.json`: one a language, all with the keys of `en.json`.

use std::collections::{BTreeMap, BTreeSet};

use crate::finding::Finding;
use crate::json::flat_object;

const FOLDER: &str = "web/lang/";
const REFERENCE: &str = "web/lang/en.json";
const EM_DASH: char = '\u{2014}';

pub fn is_language_file(path: &str) -> bool {
    path.strip_prefix(FOLDER)
        .is_some_and(|name| name.ends_with(".json") && !name.contains('/'))
}

/// `texts` holds the content of every language file, by its path.
pub fn files(texts: &BTreeMap<String, String>) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut languages = BTreeMap::new();
    for (path, text) in texts {
        let entries = match flat_object(text) {
            Ok(entries) => entries,
            Err(why) => {
                let text = format!("The file is not a flat object of texts. {why}");
                findings.push(Finding::new(path.as_str(), text));
                continue;
            }
        };
        for (key, value) in &entries {
            if value.is_empty() {
                let text = format!("The text of `{key}` is empty.");
                findings.push(Finding::new(path.as_str(), text));
            }
            // Also when it is written as an escape, which the rule for characters does not see.
            if value.contains(EM_DASH) {
                let text = format!("The text of `{key}` holds the em dash.");
                findings.push(Finding::new(path.as_str(), text));
            }
        }
        let keys: BTreeSet<String> = entries.into_iter().map(|(key, _)| key).collect();
        languages.insert(path.as_str(), keys);
    }
    if !texts.is_empty() && !texts.contains_key(REFERENCE) {
        let text = "The file is missing. The other languages are compared with it.";
        findings.push(Finding::new(REFERENCE, text));
    }
    let Some(reference) = languages.get(REFERENCE) else {
        return findings;
    };
    for (path, keys) in &languages {
        for key in reference.difference(keys) {
            let text = format!("The key `{key}` of en.json is missing.");
            findings.push(Finding::new(*path, text));
        }
        for key in keys.difference(reference) {
            let text = format!("The key `{key}` is not in en.json.");
            findings.push(Finding::new(*path, text));
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{files, is_language_file};

    fn found(texts: &[(&str, &str)]) -> Vec<String> {
        let texts: BTreeMap<String, String> = texts
            .iter()
            .map(|(name, text)| (format!("web/lang/{name}"), (*text).to_owned()))
            .collect();
        files(&texts)
            .into_iter()
            .map(|finding| finding.to_string())
            .collect()
    }

    #[test]
    fn only_json_files_of_the_folder_are_languages() {
        assert!(is_language_file("web/lang/de.json"));
        assert!(!is_language_file("web/lang/old/de.json"));
        assert!(!is_language_file("web/lang/readme.md"));
        assert!(!is_language_file("web/kit/lang/de.json"));
    }

    #[test]
    fn equal_keys_pass_and_no_file_is_no_finding() {
        let en = ("en.json", r#"{"a": "A", "b": "B"}"#);
        let de = ("de.json", r#"{"b": "Be", "a": "Ah"}"#);
        assert!(found(&[en, de]).is_empty());
        assert!(found(&[]).is_empty());
    }

    #[test]
    fn every_fault_is_named_with_file_and_key() {
        let en = ("en.json", r#"{"a": "A", "b": "B"}"#);
        let de = ("de.json", r#"{"a": "", "c": "x \u2014 y"}"#);
        let fr = ("fr.json", r#"{"a": 1}"#);
        let all = found(&[en, de, fr]).join("\n");
        for part in [
            "de.json: The text of `a` is empty.",
            "de.json: The text of `c` holds the em dash.",
            "de.json: The key `b` of en.json is missing.",
            "de.json: The key `c` is not in en.json.",
            "fr.json: The file is not a flat object of texts. Line 1:",
        ] {
            assert!(all.contains(part), "{part} in {all}");
        }
        assert_eq!(all.lines().count(), 5);
        assert_eq!(found(&[("de.json", "{}")]).len(), 1);
    }
}
