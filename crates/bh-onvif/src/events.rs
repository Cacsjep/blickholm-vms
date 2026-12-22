//! The event service by PullPoint: the device answers, it never calls us. Its questions and
//! answers.

use std::time::Duration;

use bh_media::UtcMicros;

use crate::address::{self, Door};
use crate::read::{MAX_ITEMS, Node, Read, child, child_text, children, short};
use crate::soap::{ADDRESSING, EVENTS, Question, Reference, Service, TT, WSNT};
use crate::time::parse_time;
use crate::topics::{TNS, onvif_path, path_in};
use crate::write::{element, escape};

const TOPICS: &str = "http://docs.oasis-open.org/wsn/t-1";
/// What some older devices still write addresses with.
const OLD_ADDRESSING: &str = "http://schemas.xmlsoap.org/ws/2004/08/addressing";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const CONCRETE_SET: &str = "http://www.onvif.org/ver10/tev/topicExpression/ConcreteSet";
const SUBSCRIPTION_ACTIONS: &str = "http://docs.oasis-open.org/wsn/bw-2/SubscriptionManager";

/// How long a subscription lives without a question from us.
const LIFE: &str = "PT60S";
const MESSAGES: u32 = 100;
const MAX_TOPICS: usize = 1024;
const MAX_PARAMETERS: usize = 16 * 1024;

fn ask(name: &'static str, port: &str, inside: String) -> Question {
    let mut question = Question::new(Service::Events, name, inside);
    question.action = format!("{EVENTS}/{port}/{name}Request");
    question
}

pub(crate) fn properties() -> Question {
    ask("GetEventProperties", "EventPortType", String::new())
}

/// What the device can report, as paths without prefixes.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Topics {
    pub onvif: Vec<String>,
    /// Also those of a maker.
    pub all: Vec<String>,
}

pub(crate) fn read_properties(answer: Node<'_, '_>) -> Read<Topics> {
    let set = child(answer, TOPICS, "TopicSet").ok_or("it holds no topics")?;
    let mut topics = Topics::default();
    let named = set.descendants().filter(|node| {
        node.attribute((TOPICS, "topic"))
            .is_some_and(|topic| matches!(topic.trim(), "true" | "1"))
    });
    for node in named.take(MAX_TOPICS) {
        let mut parts: Vec<(Option<&str>, &str)> = node
            .ancestors()
            .take_while(|above| *above != set)
            .map(|above| (above.tag_name().namespace(), above.tag_name().name()))
            .collect();
        parts.reverse();
        let names: Vec<&str> = parts.iter().map(|(_, name)| *name).collect();
        topics.all.push(names.join("/"));
        topics.onvif.extend(onvif_path(&parts));
    }
    Ok(topics)
}

/// `topics` are paths of ONVIF; without any, everything is reported.
pub(crate) fn create(topics: &[&str]) -> Question {
    let mut filter = String::new();
    if !topics.is_empty() {
        let all: Vec<String> = topics.iter().map(|path| format!("tns1:{path}")).collect();
        filter = format!(
            "<q:Filter><wsnt:TopicExpression xmlns:wsnt=\"{WSNT}\" xmlns:tns1=\"{TNS}\" \
             Dialect=\"{CONCRETE_SET}\">{}</wsnt:TopicExpression></q:Filter>",
            escape(&all.join("|"))
        );
    }
    let inside = filter + &element("q:InitialTerminationTime", LIFE);
    ask("CreatePullPointSubscription", "EventPortType", inside)
}

/// What a new subscription is, before its address is checked.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Created {
    pub address: String,
    pub parameters: String,
    pub until: Option<UtcMicros>,
}

pub(crate) fn read_created(answer: Node<'_, '_>) -> Read<Created> {
    let reference =
        child(answer, EVENTS, "SubscriptionReference").ok_or("it names no subscription")?;
    let (addressing, address) = [ADDRESSING, OLD_ADDRESSING]
        .into_iter()
        .find_map(|one| Some((one, child_text(reference, one, "Address")?)))
        .ok_or("its subscription has no address")?;
    let mut parameters = String::new();
    for kind in ["ReferenceParameters", "ReferenceProperties"] {
        for block in child(reference, addressing, kind)
            .into_iter()
            .flat_map(|list| list.children().filter(|block| block.is_element()))
        {
            copy(block, true, &mut parameters);
            if parameters.len() > MAX_PARAMETERS {
                return Err("its subscription is too long".to_owned());
            }
        }
    }
    Ok(Created {
        address,
        parameters,
        until: time(answer, "TerminationTime"),
    })
}

/// Writes an element anew, with prefixes of our own. How deep it is has been checked before.
fn copy(node: Node<'_, '_>, is_block: bool, out: &mut String) {
    let tag = node.tag_name();
    let name = match tag.namespace() {
        Some(namespace) => {
            let name = format!("p:{}", tag.name());
            out.push_str(&format!("<{name} xmlns:p=\"{}\"", escape(namespace)));
            name
        }
        None => {
            out.push_str(&format!("<{}", tag.name()));
            tag.name().to_owned()
        }
    };
    for (at, attribute) in node.attributes().enumerate() {
        let (name, value) = (attribute.name(), escape(attribute.value()));
        match attribute.namespace() {
            None => out.push_str(&format!(" {name}=\"{value}\"")),
            Some(XML | ADDRESSING) => {}
            Some(namespace) => out.push_str(&format!(
                " xmlns:a{at}=\"{}\" a{at}:{name}=\"{value}\"",
                escape(namespace)
            )),
        }
    }
    if is_block {
        out.push_str(" wsa:IsReferenceParameter=\"true\"");
    }
    out.push('>');
    for part in node.children() {
        if part.is_element() {
            copy(part, false, out);
        } else if part.is_text() {
            out.push_str(&escape(part.text().unwrap_or_default()));
        }
    }
    out.push_str(&format!("</{name}>"));
}

/// Both versions of the element are met, in the namespace of the call and in the shared one.
fn time(answer: Node<'_, '_>, name: &str) -> Option<UtcMicros> {
    let text = child_text(answer, EVENTS, name).or_else(|| child_text(answer, WSNT, name))?;
    parse_time(&text)
}

fn to_subscription(mut question: Question, reference: &Reference) -> Question {
    question.reference = Some(reference.clone());
    question
}

pub(crate) fn pull(reference: &Reference, wait: Duration) -> Question {
    let inside = element("q:Timeout", format!("PT{}S", wait.as_secs().max(1)))
        + &element("q:MessageLimit", MESSAGES);
    let question = ask("PullMessages", "PullPointSubscription", inside);
    to_subscription(question, reference)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pulled {
    /// The device's clock, and when the subscription ends by it.
    pub now: Option<UtcMicros>,
    pub until: Option<UtcMicros>,
    pub notices: Vec<Notice>,
}

/// One message as it came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    /// For a topic of ONVIF, its path without prefixes.
    pub path: Option<String>,
    pub topic: String,
    pub operation: Option<String>,
    pub source: Vec<(String, String)>,
    pub data: Vec<(String, String)>,
}

pub(crate) fn read_pulled(answer: Node<'_, '_>) -> Read<Pulled> {
    Ok(Pulled {
        now: time(answer, "CurrentTime"),
        until: time(answer, "TerminationTime"),
        // A device may send more than it was asked for; what we do not take now is lost, so
        // the end lies far above that.
        notices: answer
            .children()
            .filter(|node| node.has_tag_name((WSNT, "NotificationMessage")))
            .filter_map(read_notice)
            .take(MAX_TOPICS)
            .collect(),
    })
}

/// `None` for one without a topic or a message: nobody could say what it means.
fn read_notice(node: Node<'_, '_>) -> Option<Notice> {
    let named = child(node, WSNT, "Topic")?;
    let topic = crate::read::text(named)?;
    let message = child(child(node, WSNT, "Message")?, TT, "Message")?;
    let items = |part| -> Vec<(String, String)> {
        child(message, TT, part)
            .into_iter()
            .flat_map(|list| children(list, TT, "SimpleItem"))
            .filter_map(|item| {
                Some((
                    short(item.attribute("Name")?),
                    short(item.attribute("Value")?),
                ))
            })
            .take(MAX_ITEMS)
            .collect()
    };
    Some(Notice {
        path: path_in(named, &topic),
        operation: message.attribute("PropertyOperation").map(short),
        source: items("Source"),
        data: items("Data"),
        topic,
    })
}

fn manage(name: &'static str, inside: String, reference: &Reference) -> Question {
    let mut question = Question::new(Service::Events, name, inside);
    question.namespace = WSNT;
    question.action = format!("{SUBSCRIPTION_ACTIONS}/{name}Request");
    to_subscription(question, reference)
}

pub(crate) fn renew(reference: &Reference) -> Question {
    manage("Renew", element("q:TerminationTime", LIFE), reference)
}

pub(crate) fn read_renewed(answer: Node<'_, '_>) -> Read<Option<UtcMicros>> {
    Ok(time(answer, "TerminationTime"))
}

pub(crate) fn unsubscribe(reference: &Reference) -> Question {
    manage("Unsubscribe", String::new(), reference)
}

/// The subscription at the host and by the way we know.
pub(crate) fn reference(
    created: &Created,
    door: &Door,
    own_port: Option<u16>,
) -> Option<Reference> {
    Some(Reference {
        place: address::place(&created.address, door, own_port)?,
        address: created.address.clone(),
        parameters: created.parameters.clone(),
    })
}
