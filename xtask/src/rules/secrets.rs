//! Files that never belong in the tree: settings with passwords, keys and certificates with keys.

use crate::finding::Finding;
use crate::tree::extension;

/// Goes by the name alone: the content is not read and not shown.
pub fn file(path: &str) -> Option<Finding> {
    let secret = matches!(
        extension(path).as_deref(),
        Some("env" | "pem" | "key" | "pfx" | "p12")
    );
    secret.then(|| {
        let text = "A file of this kind holds secrets and never belongs in the repository. \
                    Move it out; if it was ever committed, make the secret worthless first.";
        Finding::new(path, text)
    })
}

#[cfg(test)]
mod tests {
    use super::file;

    #[test]
    fn secrets_are_found_by_name() {
        for path in [
            ".env",
            "web/.env",
            "dev.env",
            "a/server.pem",
            "server.KEY",
            "web/kit/a.pfx",
            "a.p12",
        ] {
            assert!(file(path).is_some(), "{path}");
        }
    }

    #[test]
    fn similar_names_are_free() {
        for path in ["env", "src/key.rs", "keys/readme.md", "monkey"] {
            assert_eq!(file(path), None, "{path}");
        }
    }
}
