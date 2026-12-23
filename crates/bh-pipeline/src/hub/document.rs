//! Whether an ONVIF metadata document says anything. Cameras send empty ones many times a second
//! to keep the connection. No XML is parsed: only the bytes up to the first content are looked at.

/// Whether the root holds nothing but white space and comments. What cannot be told is not empty,
/// so that nothing is lost.
pub(super) fn is_empty(document: &[u8]) -> bool {
    let document = document.strip_prefix(b"\xef\xbb\xbf").unwrap_or(document);
    let Some(root) = content(document).and_then(|bytes| bytes.strip_prefix(b"<")) else {
        return false;
    };
    if !root.first().is_some_and(|byte| is_name(*byte)) {
        return false;
    }
    let Some((tag, rest)) = tag(root) else {
        return false;
    };
    tag.ends_with(b"/") || content(rest).is_some_and(|bytes| bytes.starts_with(b"</"))
}

/// What follows after white space, comments and instructions such as the prolog. `None`: one of
/// them does not end.
fn content(mut bytes: &[u8]) -> Option<&[u8]> {
    loop {
        bytes = bytes.trim_ascii_start();
        bytes = if let Some(comment) = bytes.strip_prefix(b"<!--") {
            after(comment, b"-->")?
        } else if let Some(instruction) = bytes.strip_prefix(b"<?") {
            after(instruction, b"?>")?
        } else {
            return Some(bytes);
        };
    }
}

fn after<'a>(bytes: &'a [u8], end: &[u8]) -> Option<&'a [u8]> {
    let at = bytes.windows(end.len()).position(|part| part == end)?;
    bytes.get(at.checked_add(end.len())?..)
}

/// The inside of a start tag and what follows it. A `>` in quotes does not end it.
fn tag(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut quote = None;
    let end = bytes.iter().position(|byte| {
        match quote {
            Some(open) if open == *byte => quote = None,
            None if matches!(byte, b'"' | b'\'') => quote = Some(*byte),
            _ => {}
        }
        quote.is_none() && *byte == b'>'
    })?;
    Some((bytes.get(..end)?, bytes.get(end.checked_add(1)?..)?))
}

/// Whether the name of an element can begin so.
fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_root_without_children_is_empty() {
        for document in [
            "<tt:MetadataStream xmlns:tt=\"http://www.onvif.org/ver10/schema\"></tt:MetadataStream>",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tt:MetadataStream xmlns:tt='a'>\r\n\t </tt:MetadataStream>\n",
            "\u{feff}<?xml version=\"1.0\"?><MetadataStream/>",
            "  <MetadataStream a=\"/>\" b='>' />",
            "<!-- <a> --><MetadataStream><!-- nothing --></MetadataStream>",
        ] {
            assert!(is_empty(document.as_bytes()), "{document}");
        }
    }

    #[test]
    fn what_says_something_or_cannot_be_told_is_not_empty() {
        for document in [
            "<tt:MetadataStream xmlns:tt=\"a\"><tt:Event/></tt:MetadataStream>",
            "<?xml version=\"1.0\"?>\n<a>\n  <b></b>\n</a>",
            "<a b=\"/\"><c/></a>",
            "<a b='></a>'><c/></a>",
            "<a>text</a>",
            "<a><![CDATA[]]></a>",
            "<!DOCTYPE a><a></a>",
            "</a>",
            "<a",
            "<a b=\"></a>",
            "<a>",
            "<?xml",
            "<!-- <a></a>",
            "text",
            "",
        ] {
            assert!(!is_empty(document.as_bytes()), "{document}");
        }
    }
}
