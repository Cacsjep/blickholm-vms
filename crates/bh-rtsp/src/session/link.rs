//! One stream set up over the connection: the requests that belong to its session.

use std::sync::Arc;
use std::time::Duration;

use bh_driver::Fault;
use tokio::time::timeout;

use crate::connection::{Connection, Packets, Question, transport_refused};
use crate::message::Message;
use crate::target::Target;

/// What RFC 2326 says when the camera names no time.
const USUAL_TIMEOUT: Duration = Duration::from_secs(60);
const SHORTEST_ALIVE: Duration = Duration::from_millis(500);
const LONGEST_ALIVE: Duration = Duration::from_secs(30);
/// Nobody waits longer for a goodbye.
const GOODBYE: Duration = Duration::from_secs(2);

/// Why a request did not do what it should.
pub(crate) enum Trouble {
    /// The camera said no. The session is what it was before.
    Refused(Fault),
    /// The session is over, or the connection is of no more use.
    Over(Fault),
}

impl Trouble {
    pub fn into_fault(self) -> Fault {
        match self {
            Self::Refused(fault) | Self::Over(fault) => fault,
        }
    }
}

impl From<Fault> for Trouble {
    fn from(fault: Fault) -> Self {
        Self::Over(fault)
    }
}

pub(crate) struct Link {
    pub connection: Connection,
    pub target: Arc<Target>,
    track: String,
    aggregate: String,
    session: String,
    /// The channels of the connection for the stream and for what belongs to it (RTCP).
    pub channels: (u8, u8),
    /// How often the camera has to hear from us.
    pub alive: Duration,
    pub pausable: bool,
    /// Whether GET_PARAMETER keeps the session alive; else OPTIONS does.
    pub get_parameter: bool,
    /// Since it was set up, the session was running.
    played: bool,
}

impl Link {
    pub async fn set_up(
        connection: Connection,
        target: Arc<Target>,
        track: String,
        aggregate: String,
        known: &[String],
    ) -> Result<Self, Trouble> {
        let knows = |method: &str| known.iter().any(|name| name == method);
        let mut link = Self {
            connection,
            target,
            track,
            aggregate,
            session: String::new(),
            channels: (0, 1),
            alive: USUAL_TIMEOUT / 2,
            pausable: known.is_empty() || knows("PAUSE"),
            get_parameter: knows("GET_PARAMETER"),
            played: false,
        };
        link.set_up_track().await?;
        Ok(link)
    }

    async fn set_up_track(&mut self) -> Result<(), Trouble> {
        let question = Question {
            method: "SETUP",
            uri: &self.track,
            headers: &[("Transport", "RTP/AVP/TCP;unicast;interleaved=0-1")],
        };
        let answer = self.connection.ask(&question, &mut |_, _| {}).await?;
        if !answer.is_success() {
            return Err(self.trouble(&answer, "SETUP"));
        }
        self.channels = match answer.header("Transport") {
            None => (0, 1),
            Some(transport) => channels(transport).ok_or_else(transport_refused)?,
        };
        let (session, lasts) = session(answer.header("Session").unwrap_or_default());
        if session.is_empty() {
            return Err(Trouble::Over(Fault::AnswerNotUnderstood {
                asked: "SETUP".to_owned(),
                answer: "it names no session".to_owned(),
            }));
        }
        self.session = session.to_owned();
        self.alive = (lasts / 2).clamp(SHORTEST_ALIVE, LONGEST_ALIVE);
        self.played = false;
        Ok(())
    }

    /// Starts and pauses the stream once, see `Described::prepare`.
    pub async fn rehearse(&mut self) -> Result<(), Trouble> {
        if !self.pausable {
            return Ok(());
        }
        self.play(&mut |_, _| {}).await?;
        self.rest().await?;
        Ok(())
    }

    pub async fn play(&mut self, packets: Packets<'_>) -> Result<(), Trouble> {
        // From where on is said once; after a pause the stream goes on.
        let from: &[(&str, &str)] = if self.played {
            &[]
        } else {
            &[("Range", "npt=0.000-")]
        };
        let answer = self.ask("PLAY", from, packets).await?;
        if !answer.is_success() {
            return Err(self.trouble(&answer, "PLAY"));
        }
        self.played = true;
        Ok(())
    }

    /// Stops the stream and is ready again: by PAUSE, else by a new session, over a new
    /// connection when the camera closes the old one with it.
    pub async fn rest(&mut self) -> Result<(), Fault> {
        if self.pausable {
            match self.ask("PAUSE", &[], &mut |_, _| {}).await {
                Ok(answer) if answer.is_success() => return Ok(()),
                Ok(answer) => bh_log::info!(
                    "{}: PAUSE was refused with {}. Each pause sets the stream up anew.",
                    self.target.at.address,
                    answer.status()
                ),
                Err(fault) => bh_log::info!(
                    "{}: PAUSE failed ({}). Each pause sets the stream up anew.",
                    self.target.at.address,
                    fault.code()
                ),
            }
            self.pausable = false;
        }
        if self.tear_down().await && self.set_up_track().await.is_ok() {
            return Ok(());
        }
        self.connection.reopen().await?;
        self.set_up_track().await.map_err(Trouble::into_fault)
    }

    /// Whether the camera took it.
    pub async fn tear_down(&mut self) -> bool {
        let limit = GOODBYE.min(self.target.limits.answer);
        let goodbye = timeout(limit, self.ask("TEARDOWN", &[], &mut |_, _| {})).await;
        matches!(goodbye, Ok(Ok(answer)) if answer.is_success())
    }

    /// Sends the sign of life and gives its number; the answer comes among the packets.
    pub async fn stay_alive(&mut self) -> Result<u32, Fault> {
        let question = Question {
            method: self.alive_by(),
            uri: &self.aggregate,
            headers: &[("Session", &self.session)],
        };
        self.connection.send(&question).await
    }

    pub fn alive_by(&self) -> &'static str {
        if self.get_parameter {
            "GET_PARAMETER"
        } else {
            "OPTIONS"
        }
    }

    async fn ask(
        &mut self,
        method: &'static str,
        more: &[(&str, &str)],
        packets: Packets<'_>,
    ) -> Result<Message, Fault> {
        let mut headers = vec![("Session", self.session.as_str())];
        headers.extend(more);
        let question = Question {
            method,
            uri: &self.aggregate,
            headers: &headers,
        };
        self.connection.ask(&question, packets).await
    }

    fn trouble(&self, answer: &Message, asked: &'static str) -> Trouble {
        let fault = self.connection.refusal(answer, asked);
        // 454: the camera knows the session no more.
        if answer.status() == 454 {
            Trouble::Over(fault)
        } else {
            Trouble::Refused(fault)
        }
    }
}

/// The channels in a `Transport` header; `None` when the camera means another transport.
fn channels(transport: &str) -> Option<(u8, u8)> {
    let mut parts = transport.split(';').map(str::trim);
    let over_tcp = parts.next()?.to_ascii_uppercase().ends_with("/TCP");
    let given = parts
        .filter_map(|part| part.split_once('='))
        .find(|(name, _)| name.eq_ignore_ascii_case("interleaved"));
    match given {
        Some((_, value)) => {
            let (first, second) = value.split_once('-').unwrap_or((value, ""));
            let first: u8 = first.trim().parse().ok()?;
            let second = second.trim().parse().unwrap_or(first.wrapping_add(1));
            Some((first, second))
        }
        None => over_tcp.then_some((0, 1)),
    }
}

/// The name of the session and how long it lasts without a sign of life.
fn session(header: &str) -> (&str, Duration) {
    let mut parts = header.split(';').map(str::trim);
    let name = parts.next().unwrap_or_default();
    let lasts = parts
        .filter_map(|part| part.split_once('='))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("timeout"))
        .and_then(|(_, value)| value.trim().parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
        .map_or(USUAL_TIMEOUT, Duration::from_secs);
    (name, lasts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_those_the_camera_names() {
        for (header, expected) in [
            ("RTP/AVP/TCP;unicast;interleaved=0-1", Some((0, 1))),
            ("RTP/AVP/TCP; interleaved=4-7;ssrc=1", Some((4, 7))),
            ("RTP/AVP/TCP;Interleaved=2", Some((2, 3))),
            ("RTP/AVP/TCP;unicast", Some((0, 1))),
            ("RTP/AVP;interleaved=255", Some((255, 0))),
            ("RTP/AVP;unicast;client_port=5000-5001", None),
            ("RTP/AVP/TCP;interleaved=300-301", None),
            ("", None),
        ] {
            assert_eq!(channels(header), expected, "{header}");
        }
    }

    #[test]
    fn a_session_has_a_name_and_a_time() {
        for (header, name, seconds) in [
            ("12345678", "12345678", 60),
            ("ab ; timeout=30", "ab", 30),
            ("ab;timeout=0", "ab", 60),
            ("ab;timeout=x;y", "ab", 60),
            ("", "", 60),
        ] {
            assert_eq!(session(header), (name, Duration::from_secs(seconds)));
        }
    }
}
