//! Writes values into the templates of the requests.

use std::fmt::Display;

/// The one function that puts a value into XML, for text and for attributes. What XML 1.0
/// forbids is left out; tabs and line ends are written so that a reader does not change them.
pub(crate) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\t' => escaped.push_str("&#9;"),
            '\n' => escaped.push_str("&#10;"),
            '\r' => escaped.push_str("&#13;"),
            '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}' => {
                escaped.push(c);
            }
            _ => {}
        }
    }
    escaped
}

/// `name` with its prefix, as the template knows it.
pub(crate) fn element(name: &str, value: impl Display) -> String {
    format!("<{name}>{}</{name}>", escape(&value.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_values_come_back_as_they_were() {
        let hostile = "a</x><y b=\"1\" c='2'>&amp;]]>\t\r\n \u{e4}\u{1F600}";
        let text = format!("<r a=\"{}\">{}</r>", escape(hostile), element("x", hostile));
        let document = roxmltree::Document::parse(&text).unwrap();
        let root = document.root_element();
        assert_eq!(root.attribute("a"), Some(hostile));
        assert_eq!(root.children().count(), 1);
        assert_eq!(root.first_child().unwrap().text(), Some(hostile));
    }

    #[test]
    fn what_xml_forbids_is_left_out() {
        assert_eq!(escape("a\0b\u{1b}c\u{FFFF}"), "abc");
    }
}
