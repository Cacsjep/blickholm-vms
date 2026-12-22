//! How a value becomes text, and how a sentence is filled with values.

use std::fmt::Display;
use std::time::Duration;

use bh_media::{PictureSize, UtcMicros};
use bh_model::fingerprint::Fingerprint;

use crate::contract::connect::SignIn;
use crate::contract::describe::Function;
use crate::contract::session::{KeyFrameWay, Transport};

pub(super) type Values = Vec<(&'static str, String)>;

const NOT_KNOWN: &str = "not known";
const MAX_CHARS: usize = 200;

/// Text of a device as it may be shown: without secrets, on one line, cut.
fn plain(text: &str) -> String {
    // Cut before it is searched too, because the device chooses the length.
    let start: String = text.chars().take(5 * MAX_CHARS).collect();
    let line: String = bh_log::scrub(&start)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_CHARS)
        .collect();
    match line.trim() {
        "" => NOT_KNOWN.to_owned(),
        line => line.to_owned(),
    }
}

pub(super) trait Shown {
    fn shown(&self) -> String;
}

impl Shown for String {
    fn shown(&self) -> String {
        plain(self)
    }
}

impl<T: Shown> Shown for Option<T> {
    fn shown(&self) -> String {
        self.as_ref()
            .map_or_else(|| NOT_KNOWN.to_owned(), Shown::shown)
    }
}

impl<T: Display> Shown for Vec<T> {
    fn shown(&self) -> String {
        let items: Vec<String> = self.iter().take(MAX_CHARS).map(T::to_string).collect();
        plain(&items.join(", "))
    }
}

/// With its unit: seconds, from 2 minutes on minutes, from 2 hours on hours.
impl Shown for Duration {
    fn shown(&self) -> String {
        match self.as_secs() {
            seconds @ 0..120 => format!("{seconds} s"),
            seconds @ 120..7_200 => format!("{} min", seconds / 60),
            seconds => format!("{} h", seconds / 3_600),
        }
    }
}

macro_rules! shown_as_written {
    ($($kind:ty),+) => {
        $( impl Shown for $kind {
            fn shown(&self) -> String {
                self.to_string()
            }
        } )+
    };
}

shown_as_written!(
    u8,
    u16,
    u32,
    Fingerprint,
    PictureSize,
    UtcMicros,
    Function,
    KeyFrameWay,
    SignIn,
    Transport
);

/// Puts each value in the place of its `{name}`. A `{` inside a value stays what it is.
pub(super) fn fill(template: &str, values: &[(&'static str, String)]) -> String {
    let mut text = String::new();
    let mut rest = template;
    while let Some((before, behind)) = rest.split_once('{') {
        let (name, after) = behind.split_once('}').unwrap_or((behind, ""));
        let value = values.iter().find(|(given, _)| *given == name);
        text.push_str(before);
        text.push_str(value.map_or(NOT_KNOWN, |(_, value)| value.as_str()));
        rest = after;
    }
    text.push_str(rest);
    text
}

/// Any value of the type, to walk the whole list of faults.
#[cfg(test)]
pub(super) trait Example {
    fn example() -> Self;
}

#[cfg(test)]
mod examples {
    use super::*;

    impl<T: Example> Example for Option<T> {
        fn example() -> Self {
            Some(T::example())
        }
    }

    impl<T: Example> Example for Vec<T> {
        fn example() -> Self {
            vec![T::example()]
        }
    }

    macro_rules! examples {
        ($($kind:ty: $value:expr),+ $(,)?) => {
            $( impl Example for $kind {
                fn example() -> Self {
                    $value
                }
            } )+
        };
    }

    examples!(
        String: "x".to_owned(),
        u8: 7,
        u16: 7,
        u32: 7,
        Duration: Duration::from_secs(840),
        UtcMicros: UtcMicros::new(0).unwrap(),
        Fingerprint: Fingerprint::parse(&"ab".repeat(32)).unwrap(),
        PictureSize: PictureSize::new(640, 360).unwrap(),
        Function: Function::Ptz,
        KeyFrameWay: KeyFrameWay::Rtcp,
        SignIn: SignIn::Digest,
        Transport: Transport::Tcp,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_of_a_device_is_cut_and_harmless() {
        assert_eq!("a\r\nb".to_owned().shown(), "a  b");
        assert_eq!(" \n".to_owned().shown(), NOT_KNOWN);
        assert_eq!("é".repeat(5000).shown().chars().count(), MAX_CHARS);
        let echoed = "bad password=hunter2".to_owned().shown();
        assert!(!echoed.contains("hunter2"), "{echoed}");
    }

    #[test]
    fn what_the_device_does_not_say_is_not_known() {
        assert_eq!(None::<u32>.shown(), NOT_KNOWN);
        assert_eq!(Vec::<String>::new().shown(), NOT_KNOWN);
        assert_eq!(vec![Transport::Tcp, Transport::Udp].shown(), "TCP, UDP");
    }

    #[test]
    fn a_duration_has_its_unit() {
        for (seconds, text) in [(0, "0 s"), (119, "119 s"), (840, "14 min"), (7_200, "2 h")] {
            assert_eq!(Duration::from_secs(seconds).shown(), text);
        }
    }

    #[test]
    fn a_sentence_is_filled_once() {
        let values = [("a", "{b}".to_owned()), ("b", "2".to_owned())];
        assert_eq!(fill("{a} and {b}.", &values), "{b} and 2.");
        assert_eq!(fill("No {c}.", &values), "No not known.");
        assert_eq!(fill("Plain.", &values), "Plain.");
    }
}
