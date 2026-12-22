//! What the tray app is started with.

use bh_model::service::ServiceKind;

use crate::texts::{Message, key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Arguments {
    pub(crate) service: ServiceKind,
    /// Open the window at once, and wait for an instance that is about to end.
    pub(crate) show: bool,
    /// Only open the web page of the management server in the browser, and end.
    pub(crate) open_web: bool,
}

pub(crate) const OPEN_WEB: &str = "--open-web";

impl Arguments {
    /// Reads the arguments after the name of the program. The error holds what was
    /// given and does not fit; its text says how it is done.
    pub(crate) fn parse(given: impl IntoIterator<Item = String>) -> Result<Self, Message> {
        let mut given = given.into_iter();
        let mut service = None;
        let (mut show, mut open_web) = (false, false);
        while let Some(argument) = given.next() {
            match argument.as_str() {
                "--service" => service = Some(kind(given.next().as_deref())?),
                "--show" => show = true,
                OPEN_WEB => open_web = true,
                other => return Err(refused(other)),
            }
        }
        let service = service.ok_or_else(|| refused(""))?;
        // A recording server has no page, and there is no window to show.
        if open_web && (show || service != ServiceKind::Management) {
            return Err(refused(OPEN_WEB));
        }
        Ok(Self {
            service,
            show,
            open_web,
        })
    }
}

fn kind(name: Option<&str>) -> Result<ServiceKind, Message> {
    match name {
        Some("management") => Ok(ServiceKind::Management),
        Some("recording") => Ok(ServiceKind::Recording),
        Some(other) => Err(refused(other)),
        None => Err(refused("--service")),
    }
}

fn refused(given: &str) -> Message {
    Message::new(key::BAD_START).with("given", format!("{given:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(given: &[&str]) -> Result<Arguments, Message> {
        Arguments::parse(given.iter().map(|text| (*text).to_owned()))
    }

    #[test]
    fn the_service_and_the_window() {
        let expected = |service, show| {
            Ok(Arguments {
                service,
                show,
                open_web: false,
            })
        };
        assert_eq!(
            parse(&["--service", "management"]),
            expected(ServiceKind::Management, false)
        );
        assert_eq!(
            parse(&["--show", "--service", "recording"]),
            expected(ServiceKind::Recording, true)
        );
    }

    #[test]
    fn the_web_page_is_for_the_management_server_and_alone() {
        let expected = Ok(Arguments {
            service: ServiceKind::Management,
            show: false,
            open_web: true,
        });
        assert_eq!(parse(&["--service", "management", OPEN_WEB]), expected);
        assert_eq!(parse(&[OPEN_WEB, "--service", "management"]), expected);
        assert_eq!(parse(&[OPEN_WEB]), Err(refused("")));
        for given in [
            &["--service", "recording", OPEN_WEB][..],
            &["--service", "management", "--show", OPEN_WEB],
        ] {
            assert_eq!(parse(given), Err(refused(OPEN_WEB)));
        }
    }

    #[test]
    fn anything_else_is_refused_and_named() {
        let cases: [(&[&str], &str); 5] = [
            (&[], ""),
            (&["--show"], ""),
            (&["--service"], "--service"),
            (&["--service", "camera"], "camera"),
            (&["--service", "recording", "now"], "now"),
        ];
        for (given, named) in cases {
            assert_eq!(parse(given), Err(refused(named)));
        }
    }
}
