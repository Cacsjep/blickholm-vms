//! Looks over an answer before the XML parser gets it: one pass over the text, with upper ends
//! for everything a parser could be worn out with.

/// Reading from the network stops here, too.
pub(crate) const MAX_ANSWER: usize = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_TAG: usize = 64 * 1024;
const MAX_ATTRIBUTES: usize = 256;
/// Attributes of all open tags together. Among them are the declared namespaces, and the parser
/// looks through all of them for each name.
const MAX_OPEN_ATTRIBUTES: usize = 1024;

/// The text of an answer that is safe to parse, or why it is refused.
pub(crate) fn check(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_ANSWER {
        return Err("it is larger than 2 MB".to_owned());
    }
    if bytes.starts_with(&[0xFE, 0xFF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.iter().take(4).any(|byte| *byte == 0)
    {
        return Err("it is written in UTF-16".to_owned());
    }
    let text = String::from_utf8_lossy(bytes);
    // Some devices send a mark of the encoding, empty lines or a zero byte around it.
    let text = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\0' | '\u{FEFF}'));
    if !text.starts_with('<') {
        return Err("it is not XML".to_owned());
    }
    look_over(text)?;
    Ok(text.to_owned())
}

fn look_over(text: &str) -> Result<(), String> {
    let mut rest = text;
    let mut open: Vec<usize> = Vec::new();
    let mut attributes = 0_usize;
    while let Some((_, tag)) = rest.split_once('<') {
        rest = if let Some(comment) = tag.strip_prefix("!--") {
            behind(comment, "-->")?
        } else if let Some(data) = tag.strip_prefix("![CDATA[") {
            behind(data, "]]>")?
        } else if tag.starts_with('!') {
            return Err("it holds a document type (DTD)".to_owned());
        } else if let Some(instruction) = tag.strip_prefix('?') {
            behind(instruction, "?>")?
        } else if let Some(end) = tag.strip_prefix('/') {
            attributes = attributes.saturating_sub(open.pop().unwrap_or(0));
            behind(end, ">")?
        } else {
            let (own, closed, rest) = start_tag(tag)?;
            if !closed {
                open.push(own);
                attributes = attributes.saturating_add(own);
                if open.len() > MAX_DEPTH {
                    return Err(format!("it is nested deeper than {MAX_DEPTH} levels"));
                }
                if attributes > MAX_OPEN_ATTRIBUTES {
                    return Err("it holds too many attributes".to_owned());
                }
            }
            rest
        };
    }
    Ok(())
}

fn behind<'a>(text: &'a str, end: &str) -> Result<&'a str, String> {
    text.split_once(end)
        .map(|(_, rest)| rest)
        .ok_or_else(cut_off)
}

fn cut_off() -> String {
    "it is cut off".to_owned()
}

/// How many attributes it has, whether it closes itself, and what follows.
fn start_tag(text: &str) -> Result<(usize, bool, &str), String> {
    let (mut quote, mut last, mut attributes) = (None, b' ', 0_usize);
    for (at, byte) in text.bytes().enumerate() {
        if at >= MAX_TAG {
            return Err("one of its tags is larger than 64 KB".to_owned());
        }
        match (quote, byte) {
            (Some(open), byte) => {
                if byte == open {
                    quote = None;
                }
            }
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'=') => {
                attributes += 1;
                if attributes > MAX_ATTRIBUTES {
                    return Err("one of its tags has too many attributes".to_owned());
                }
            }
            (None, b'>') => {
                let rest = text.get(at + 1..).unwrap_or_default();
                return Ok((attributes, last == b'/', rest));
            }
            (None, _) => {}
        }
        last = byte;
    }
    Err(cut_off())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(text: &str) -> String {
        check(text.as_bytes()).unwrap_err()
    }

    #[test]
    fn ordinary_answers_pass() {
        for text in [
            "<a/>",
            "<?xml version=\"1.0\"?><!-- <b> --><a x='>' y=\"/>\"><b/><![CDATA[<c>]]></a>",
        ] {
            assert_eq!(check(text.as_bytes()).unwrap(), text);
        }
        assert_eq!(check(b"\xEF\xBB\xBF\r\n<a/>\r\n\0").unwrap(), "<a/>");
        assert_eq!(check(b"<a>\xE4</a>").unwrap(), "<a>\u{FFFD}</a>");
    }

    #[test]
    fn depth_has_an_end() {
        let nested = |depth: usize| "<a>".repeat(depth) + &"</a>".repeat(depth);
        assert!(check(nested(64).as_bytes()).is_ok());
        assert!(refused(&nested(65)).contains("deeper"));
        assert!(refused(&nested(10_000)).contains("deeper"));
        assert!(check(("<r>".to_owned() + &"<a></a>".repeat(1000) + "</r>").as_bytes()).is_ok());
    }

    #[test]
    fn size_and_attributes_have_an_end() {
        assert!(check(&vec![b' '; MAX_ANSWER + 1]).is_err());
        let many = |count: usize| {
            let list: String = (0..count).map(|n| format!(" a{n}='x'")).collect();
            format!("<a{list}>")
        };
        assert!(check(many(256).as_bytes()).is_ok());
        assert!(refused(&many(257)).contains("attributes"));
        assert!(refused(&many(100_000)).contains("attributes"));
        assert!(refused(&many(200).repeat(6)).contains("attributes"));
        assert!(refused(&format!("<a b='{}'/>", "x".repeat(MAX_TAG))).contains("64 KB"));
    }

    #[test]
    fn what_is_no_answer_is_refused() {
        assert!(refused("<!DOCTYPE a [<!ENTITY b 'c'>]><a>&b;</a>").contains("DTD"));
        assert!(refused("<a b='1").contains("cut off"));
        assert!(refused("<a><!-- ").contains("cut off"));
        assert!(refused("Not found").contains("not XML"));
        assert!(refused("").contains("not XML"));
        assert!(check(b"\xFF\xFE<\0a\0/\0>\0").is_err());
        assert!(check(b"<\0a\0/\0>\0").is_err());
    }
}
