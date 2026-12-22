//! Which topic of a camera means what to us, and the event that comes of it.

use bh_driver::{EventKind, EventState};

use crate::events::Notice;
use crate::read::{Node, truth};

/// The namespace of ONVIF's own topics.
pub(crate) const TNS: &str = "http://www.onvif.org/ver10/topics";

/// Something a camera reported. Its own clock is left out: the receiver notes the time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraEvent {
    pub kind: EventKind,
    /// `None`: the camera does not say where.
    pub source: Option<EventSource>,
    /// The rule in the camera that found it. Motion of a sensor lasts while one rule does.
    pub rule: Option<String>,
    /// `None`: a moment without an end.
    pub state: Option<EventState>,
    /// Not something that happened now, but how things stand at the beginning.
    pub present: bool,
    /// In the camera's words.
    pub topic: String,
}

/// Where an event comes from, such as the item `InputToken` with the token of an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventSource {
    pub item: String,
    pub token: String,
}

/// A topic we know. Those of motion stand in the order in which they are taken.
pub(crate) struct Known {
    pub kind: EventKind,
    /// Without the prefix, which every device may choose.
    pub path: &'static str,
    value: &'static str,
}

const SOURCES: [&str; 5] = [
    "Source",
    "VideoSource",
    "VideoSourceConfigurationToken",
    "VideoSourceToken",
    "InputToken",
];

const fn known(kind: EventKind, path: &'static str, value: &'static str) -> Known {
    Known { kind, path, value }
}

pub(crate) static KNOWN: [Known; 13] = [
    known(EventKind::Motion, "VideoSource/MotionAlarm", "State"),
    known(
        EventKind::Motion,
        "RuleEngine/MotionRegionDetector/Motion",
        "State",
    ),
    known(
        EventKind::Motion,
        "RuleEngine/CellMotionDetector/Motion",
        "IsMotion",
    ),
    tampering("VideoSource/GlobalSceneChange/ImagingService"),
    tampering("VideoSource/GlobalSceneChange/AnalyticsService"),
    tampering("VideoSource/ImageTooDark/ImagingService"),
    tampering("VideoSource/ImageTooDark/AnalyticsService"),
    tampering("VideoSource/ImageTooBright/ImagingService"),
    tampering("VideoSource/ImageTooBright/AnalyticsService"),
    tampering("VideoSource/ImageTooBlurry/ImagingService"),
    tampering("VideoSource/ImageTooBlurry/AnalyticsService"),
    tampering("VideoSource/SignalLoss"),
    known(
        EventKind::Input,
        "Device/Trigger/DigitalInput",
        "LogicalState",
    ),
];

const fn tampering(path: &'static str) -> Known {
    known(EventKind::Tampering, path, "State")
}

/// The path of a topic of ONVIF, for `KNOWN`. `None` when a part of it is a maker's own.
pub(crate) fn onvif_path(parts: &[(Option<&str>, &str)]) -> Option<String> {
    let ours = parts.iter().enumerate().all(|(at, (namespace, _))| {
        // Below the first part ONVIF writes no prefix, and some devices do.
        *namespace == Some(TNS) || (at > 0 && namespace.is_none())
    });
    let names: Vec<&str> = parts.iter().map(|(_, name)| *name).collect();
    ours.then(|| names.join("/"))
}

/// The same for a topic in a text, such as `tns1:VideoSource/MotionAlarm`. The prefix means
/// what `node` says it means.
pub(crate) fn path_in(node: Node<'_, '_>, text: &str) -> Option<String> {
    let parts: Option<Vec<(Option<&str>, &str)>> = text
        .split('/')
        .map(|part| match part.split_once(':') {
            Some((prefix, name)) => Some((Some(node.lookup_namespace_uri(Some(prefix))?), name)),
            None => Some((None, part)),
        })
        .collect();
    onvif_path(&parts?)
}

/// The motion topic to listen to: only one, so no motion counts twice.
pub(crate) fn best_motion(has: impl Fn(&str) -> bool) -> Option<&'static str> {
    KNOWN
        .iter()
        .filter(|known| known.kind == EventKind::Motion)
        .find(|known| has(known.path))
        .map(|known| known.path)
}

pub(crate) fn event(notice: &Notice) -> CameraEvent {
    let known = notice
        .path
        .as_ref()
        .and_then(|path| KNOWN.iter().find(|known| known.path == path));
    let find = |items: &[(String, String)], wanted: &str| {
        items.iter().find(|(name, _)| name == wanted).cloned()
    };
    let source = SOURCES
        .iter()
        .find_map(|name| find(&notice.source, name))
        .or_else(|| {
            let mut others = notice.source.iter().filter(|(name, _)| name != "Rule");
            others.next().cloned()
        });
    let value = known
        .and_then(|known| find(&notice.data, known.value))
        .and_then(|(_, value)| truth(&value))
        .or_else(|| notice.data.iter().find_map(|(_, value)| boolean(value)));
    let operation = notice.operation.as_deref();
    // A property that is taken away no longer holds.
    let value = value
        .filter(|_| operation != Some("Deleted"))
        .or_else(|| (operation == Some("Deleted")).then_some(false));
    CameraEvent {
        kind: known.map_or_else(
            || EventKind::Other(notice.topic.clone()),
            |known| known.kind.clone(),
        ),
        source: source.map(|(item, token)| EventSource { item, token }),
        rule: find(&notice.source, "Rule").map(|(_, rule)| rule),
        state: value.map(|on| {
            if on {
                EventState::Start
            } else {
                EventState::End
            }
        }),
        present: operation == Some("Initialized"),
        topic: notice.topic.clone(),
    }
}

/// Stricter than `truth`: in an item we do not know, `1` may be a count.
fn boolean(text: &str) -> Option<bool> {
    text.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn notice(path: Option<&str>, source: &[(&str, &str)], data: &[(&str, &str)]) -> Notice {
        Notice {
            path: path.map(str::to_owned),
            topic: "x:Raw/Topic".to_owned(),
            operation: Some("Changed".to_owned()),
            source: items(source),
            data: items(data),
        }
    }

    #[test]
    fn motion_with_a_rule_is_read() {
        let event = event(&notice(
            Some("RuleEngine/CellMotionDetector/Motion"),
            &[("Rule", "r1"), ("VideoSourceConfigurationToken", "v1")],
            &[("IsMotion", "true")],
        ));
        assert_eq!(event.kind, EventKind::Motion);
        assert_eq!(event.state, Some(EventState::Start));
        assert_eq!(event.rule.as_deref(), Some("r1"));
        assert_eq!(event.source.unwrap().token, "v1");
        assert!(!event.present);
    }

    #[test]
    fn an_input_is_read_in_the_ways_devices_write_it() {
        for (value, state) in [
            ("true", Some(EventState::Start)),
            ("1", Some(EventState::Start)),
            ("inactive", Some(EventState::End)),
            ("odd", None),
        ] {
            let event = event(&notice(
                Some("Device/Trigger/DigitalInput"),
                &[("InputToken", "3")],
                &[("LogicalState", value)],
            ));
            assert_eq!(event.kind, EventKind::Input);
            assert_eq!(event.state, state);
        }
    }

    #[test]
    fn the_unknown_keeps_its_name() {
        let event = event(&notice(
            None,
            &[("Rule", "r")],
            &[("Count", "1"), ("On", "false")],
        ));
        assert_eq!(event.kind, EventKind::Other("x:Raw/Topic".to_owned()));
        assert_eq!(event.state, Some(EventState::End));
        assert_eq!(event.source, None);
    }

    #[test]
    fn first_and_last_state_are_marked() {
        let mut first = notice(Some("VideoSource/MotionAlarm"), &[], &[("State", "true")]);
        first.operation = Some("Initialized".to_owned());
        assert!(event(&first).present);
        first.operation = Some("Deleted".to_owned());
        assert_eq!(event(&first).state, Some(EventState::End));
        first.data.clear();
        first.operation = None;
        assert_eq!(event(&first).state, None);
    }

    #[test]
    fn a_topic_is_compared_by_its_namespace() {
        let text = format!("<a xmlns:x='{TNS}' xmlns:tns1='urn:other'/>");
        let document = roxmltree::Document::parse(&text).unwrap();
        let path = |topic| path_in(document.root_element(), topic);
        let motion = Some("VideoSource/MotionAlarm");
        assert_eq!(path("x:VideoSource/MotionAlarm").as_deref(), motion);
        assert_eq!(path("x:VideoSource/x:MotionAlarm").as_deref(), motion);
        for other in [
            "tns1:VideoSource/MotionAlarm",
            "VideoSource/MotionAlarm",
            "y:VideoSource/MotionAlarm",
            "x:VideoSource/tns1:MotionAlarm",
        ] {
            assert_eq!(path(other), None, "{other}");
        }
    }

    #[test]
    fn the_first_motion_topic_that_exists_is_taken() {
        assert_eq!(best_motion(|_| true), Some("VideoSource/MotionAlarm"));
        assert_eq!(best_motion(|_| false), None);
        assert_eq!(
            best_motion(|path| path.starts_with("RuleEngine")),
            Some("RuleEngine/MotionRegionDetector/Motion")
        );
    }
}
