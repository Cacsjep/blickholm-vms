//! Opens the answer of a device and finds things in it, by namespace and never by prefix.

use std::str::FromStr;

use roxmltree::{Document, ParsingOptions};

pub(crate) use roxmltree::Node;

use crate::fault::SoapFault;
use crate::guard;
use crate::soap::{SOAP_11, SOAP_12, TT};

/// How many elements one answer may have.
const MAX_NODES: u32 = 100_000;
/// Of each list that is kept; the rest is dropped.
pub(crate) const MAX_ITEMS: usize = 256;
const MAX_TEXT: usize = 4096;

/// The error says in a few words what is wrong with the answer.
pub(crate) type Read<T> = Result<T, String>;

/// Reads the element inside the body of an answer.
pub(crate) type Reader<T> = fn(Node<'_, '_>) -> Read<T>;

#[derive(Debug)]
pub(crate) enum Opened<T> {
    Answer(T),
    Fault(SoapFault),
}

/// Opens an answer to the call `name` of `namespace`.
pub(crate) fn open<T>(
    bytes: &[u8],
    namespace: &str,
    name: &str,
    read: Reader<T>,
) -> Read<Opened<T>> {
    let text = guard::check(bytes)?;
    let document = tree(&text)?;
    let envelope = document.root_element();
    let soap = [SOAP_12, SOAP_11]
        .into_iter()
        .find(|soap| envelope.has_tag_name((*soap, "Envelope")))
        .ok_or_else(|| "it is no SOAP envelope".to_owned())?;
    let content = child(envelope, soap, "Body")
        .and_then(|body| body.first_element_child())
        .ok_or_else(|| "its body is empty".to_owned())?;
    if content.has_tag_name((soap, "Fault")) {
        return Ok(Opened::Fault(SoapFault::read(content)));
    }
    let found = content.tag_name();
    if found.namespace() != Some(namespace) || found.name().strip_suffix("Response") != Some(name) {
        return Err(format!("it holds {}", short(found.name())));
    }
    read(content).map(Opened::Answer)
}

/// `text` has been through the guard.
pub(crate) fn tree(text: &str) -> Read<Document<'_>> {
    let options = ParsingOptions {
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, options).map_err(|error| error.to_string())
}

pub(crate) fn child<'a, 'i>(
    node: Node<'a, 'i>,
    namespace: &str,
    name: &str,
) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|child| child.has_tag_name((namespace, name)))
}

/// At most `MAX_ITEMS` of them.
pub(crate) fn children<'a, 'i>(
    node: Node<'a, 'i>,
    namespace: &'static str,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children()
        .filter(move |child| child.has_tag_name((namespace, name)))
        .take(MAX_ITEMS)
}

/// All text directly inside, trimmed and cut. `None` when there is none.
pub(crate) fn text(node: Node<'_, '_>) -> Option<String> {
    let mut all = String::new();
    for part in node.children().filter(|part| part.is_text()) {
        all.push_str(part.text().unwrap_or_default());
        if all.len() > MAX_TEXT {
            break;
        }
    }
    let all = short(all.trim());
    (!all.is_empty()).then_some(all)
}

pub(crate) fn child_text(node: Node<'_, '_>, namespace: &str, name: &str) -> Option<String> {
    text(child(node, namespace, name)?)
}

/// The value of a child of the shared types.
pub(crate) fn value<T: FromStr>(node: Node<'_, '_>, name: &str) -> Option<T> {
    child_text(node, TT, name)?.parse().ok()
}

pub(crate) fn attribute<T: FromStr>(node: Node<'_, '_>, name: &str) -> Option<T> {
    node.attribute(name)?.trim().parse().ok()
}

/// XML writes a truth in two ways, and devices in some more.
pub(crate) fn truth(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "active" | "on" => Some(true),
        "false" | "0" | "inactive" | "off" => Some(false),
        _ => None,
    }
}

/// Cut to what we keep of a text.
pub(crate) fn short(text: &str) -> String {
    let mut kept = String::new();
    for c in text.chars() {
        if kept.len() + c.len_utf8() > MAX_TEXT {
            break;
        }
        kept.push(c);
    }
    kept
}

/// For calls whose answer says nothing but that it was done.
pub(crate) fn nothing(_: Node<'_, '_>) -> Read<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(text: &str) -> Read<Opened<Option<String>>> {
        open(text.as_bytes(), "urn:a", "Get", |node| {
            Ok(child_text(node, "urn:a", "X"))
        })
    }

    fn read(text: &str) -> Option<String> {
        match opened(text) {
            Ok(Opened::Answer(answer)) => answer,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn prefixes_do_not_matter() {
        for text in [
            "<e:Envelope xmlns:e='http://www.w3.org/2003/05/soap-envelope'><e:Header/><e:Body>\
             <GetResponse xmlns='urn:a'><X> 1 </X></GetResponse></e:Body></e:Envelope>",
            "<Envelope xmlns='http://schemas.xmlsoap.org/soap/envelope/'><Body>\
             <z:GetResponse xmlns:z='urn:a' xmlns:y='urn:b'><y:X>2</y:X><z:X><!-- c -->1</z:X>\
             </z:GetResponse></Body></Envelope>",
        ] {
            assert_eq!(read(text).as_deref(), Some("1"));
        }
    }

    #[test]
    fn what_is_no_answer_says_why() {
        let soap = |inside: &str| {
            format!("<e:Envelope xmlns:e='{SOAP_12}'><e:Body>{inside}</e:Body></e:Envelope>")
        };
        for (text, why) in [
            ("<html/>".to_owned(), "no SOAP"),
            (soap(""), "empty"),
            (soap("<GetResponse/>"), "GetResponse"),
            (soap("<OtherResponse xmlns='urn:a'/>"), "OtherResponse"),
            (soap("<a:GetResponse/>"), "a"),
            (soap("<GetResponse xmlns='urn:a'>"), ""),
            (soap(&"<a/>".repeat(100_001)), "nodes"),
        ] {
            let said = opened(&text).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn a_long_text_is_cut_between_letters() {
        assert_eq!(short(&"\u{e4}".repeat(3000)).len(), MAX_TEXT);
    }
}
