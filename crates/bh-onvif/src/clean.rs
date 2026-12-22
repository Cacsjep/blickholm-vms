//! Takes logins out of what a camera answered, before it goes into an error or a log line. It
//! works on the bare text, because what goes there is often XML that nobody could read.

const MASK: &str = "***";
/// More than an error keeps, so that a cut never lies inside what is seen.
const MAX_BYTES: usize = 16 * 1024;
/// An element whose name holds one of these loses its content.
const SECRET: [&str; 6] = [
    "password",
    "usernametoken",
    "nonce",
    "secret",
    "passphrase",
    "securitytoken",
];

/// `password` is the one we signed in with: it goes wherever it stands.
pub(crate) fn clean(raw: &[u8], password: Option<&str>) -> String {
    let start = String::from_utf8_lossy(raw.get(..MAX_BYTES).unwrap_or(raw));
    let mut text = without_logins(&without_elements(&start));
    if let Some(password) = password.filter(|password| !password.is_empty()) {
        text = text.replace(password, MASK);
        text = text.replace(&crate::write::escape(password), MASK);
    }
    text
}

fn without_elements(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, tag)) = rest.split_once('<') {
        clean.push_str(before);
        clean.push('<');
        rest = tag;
        let end = tag
            .find(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))
            .unwrap_or(tag.len());
        let (name, behind) = tag.split_at(end);
        let lower = name.to_ascii_lowercase();
        if name.is_empty() || !SECRET.iter().any(|secret| lower.contains(secret)) {
            continue;
        }
        clean.push_str(name);
        clean.push('>');
        clean.push_str(MASK);
        // Without its end the rest cannot be trusted and is left out.
        rest = match behind.split_once('>') {
            Some((attributes, content)) if attributes.ends_with('/') => content,
            Some((_, content)) => content
                .find(&format!("</{name}"))
                .and_then(|end| content.get(end..))
                .unwrap_or_default(),
            None => "",
        };
    }
    clean.push_str(rest);
    clean
}

/// `rtsp://user:password@host` becomes `rtsp://***@host`.
fn without_logins(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, address)) = rest.split_once("://") {
        clean.push_str(before);
        clean.push_str("://");
        let end = address
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '<' | '"' | '\''))
            .unwrap_or(address.len());
        let (host, behind) = address.split_at(end);
        match host.rsplit_once('@') {
            Some((_, host)) => {
                clean.push_str(MASK);
                clean.push('@');
                clean.push_str(host);
            }
            None => clean.push_str(host),
        }
        rest = behind;
    }
    clean.push_str(rest);
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(text: &str) -> String {
        clean(text.as_bytes(), Some("pa<ss"))
    }

    #[test]
    fn logins_are_taken_out() {
        for (raw, clean) in [
            (
                "<a><w:Password Type='x'>abc</w:Password><b>1</b></a>",
                "<a><w:Password>***</w:Password><b>1</b></a>",
            ),
            (
                "<UsernameToken><Username>u</Username></UsernameToken>.",
                "<UsernameToken>***</UsernameToken>.",
            ),
            ("<Nonce>abc", "<Nonce>***"),
            ("<Password", "<Password>***"),
            ("<Password/><b>1</b>", "<Password>***<b>1</b>"),
            (
                "<Uri>rtsp://u:p@192.0.2.1/x</Uri>",
                "<Uri>rtsp://***@192.0.2.1/x</Uri>",
            ),
            ("it said pa<ss and pa&lt;ss", "it said *** and ***"),
        ] {
            assert_eq!(cleaned(raw), clean);
        }
    }

    #[test]
    fn everything_else_stays() {
        let text = "<a UsernameToken='true'><b>x < y</b> http://192.0.2.1/p@q</a>";
        assert_eq!(clean(text.as_bytes(), None), text);
        assert_eq!(clean(text.as_bytes(), Some("")), text);
    }

    #[test]
    fn a_long_answer_is_cut() {
        assert_eq!(clean(&vec![b'x'; 100_000], None).len(), MAX_BYTES);
    }
}
