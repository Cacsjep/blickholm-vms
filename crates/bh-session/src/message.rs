//! What is said over the media connection as JSON, in both directions.

use bh_model::error::ApiError;
use bh_model::id::SensorId;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use super::beside::Part;
use super::codec::Setup;
use super::state::Told;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(super) enum Ask {
    /// The first message: for whom the management server opened the connection.
    Hello {
        user: Person,
    },
    /// Of somebody who comes directly. Not taken yet.
    Ticket {},
    Open {
        track: u16,
        sensor: String,
        #[serde(default)]
        stream: Wanted,
        /// Of the picture's place, in pixels of the screen.
        #[serde(default)]
        width: u32,
    },
    Live {
        #[serde(default)]
        req: u32,
        tracks: Vec<u16>,
    },
    Goto {
        #[serde(default)]
        req: u32,
        tracks: Vec<u16>,
        at: String,
        #[serde(default)]
        frames: Frames,
    },
    Play {
        #[serde(default)]
        req: u32,
        tracks: Vec<u16>,
        from: String,
        #[serde(default)]
        direction: Way,
        #[serde(default)]
        frames: Frames,
    },
    /// What the viewer wants beside the video, until it says something else or opens the track
    /// anew. The video goes on undisturbed.
    Parts {
        tracks: Vec<u16>,
        #[serde(default)]
        sound: bool,
        #[serde(default)]
        metadata: bool,
        /// The moment the page shows while it plays a recording: what was sent ahead of it has
        /// no sound yet, and gets it from there on.
        #[serde(default)]
        from: Option<String>,
    },
    /// Whether the viewer wants to see what moves at the camera now. Off until it says so.
    Motion {
        tracks: Vec<u16>,
        on: bool,
    },
    More {
        /// `None`: each track that plays.
        #[serde(default)]
        track: Option<u16>,
        bytes: u32,
    },
    Stop {
        tracks: Vec<u16>,
    },
    /// From the click to the first picture.
    Shown {
        track: u16,
        ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct Person {
    pub(super) id: String,
    #[serde(default)]
    pub(super) name: String,
}

/// Which stream of the camera: by the width of the cell, or by its use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Wanted {
    #[default]
    Auto,
    Live,
    LiveSmall,
    Analysis,
    Recording,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Frames {
    #[default]
    All,
    /// Start points only.
    Key,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Way {
    #[default]
    Forward,
    Backward,
}

/// Times are text such as `2027-03-01T13:03:27.400Z`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub(super) enum Say {
    Config {
        track: u16,
        /// The number in the header of each frame that is decoded with it.
        config: u32,
        kind: &'static str,
        #[serde(flatten)]
        setup: Setup,
    },
    /// What there is beside the video where the track is now, live or recorded. Said before the
    /// first answer and when it is something else.
    Parts {
        track: u16,
        parts: Vec<Part>,
    },
    Position {
        track: u16,
        req: u32,
        from: Option<String>,
        to: Option<String>,
        /// The nearest recorded moments when nothing was at the one asked for.
        before: Option<String>,
        after: Option<String>,
        gap: Option<Gap>,
        /// How many frames the answer has. 0: nothing was recorded there; while playing it goes
        /// on at `from`.
        frames: u32,
    },
    State(Box<Told>),
    /// What moves at the camera now.
    Motion {
        track: u16,
        /// When it was said, which is shortly after the picture.
        time: Option<String>,
        on: bool,
        value: u8,
        /// The cells that changed, one bit each, in base64. `None` while no pictures are looked at.
        cells: Option<String>,
    },
    Error {
        /// Without a track it is about the connection.
        #[serde(skip_serializing_if = "Option::is_none")]
        track: Option<u16>,
        #[serde(skip_serializing_if = "Option::is_none")]
        req: Option<u32>,
        /// About this part alone: the video goes on.
        #[serde(skip_serializing_if = "Option::is_none")]
        kind: Option<&'static str>,
        error: ApiError,
    },
    /// Nothing more follows.
    End {
        track: u16,
        req: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Gap {
    pub(super) reason: Option<&'static str>,
    pub(super) from: Option<String>,
    pub(super) to: Option<String>,
}

pub(super) fn text(say: &Say) -> String {
    // Our types are plain fields with names, which always become JSON.
    serde_json::to_string(say).unwrap_or_default()
}

pub(super) fn read(text: &str) -> Result<Ask, ApiError> {
    serde_json::from_str(text).map_err(|why| {
        let known = serde_json::from_str::<Json>(text).ok();
        let what = known
            .as_ref()
            .and_then(|message| message.get("do")?.as_str())
            .unwrap_or("a message");
        let what: String = what.chars().take(40).collect();
        let sentence = format!(
            "The recording server did not understand {what:?} ({why}), probably because the \
             page and the server have different versions: load the page again, and update the \
             older of both."
        );
        ApiError::new("media.bad_message", sentence)
            .with("message", what)
            .with("reason", why.to_string())
    })
}

pub(super) fn not_ours() -> ApiError {
    ApiError::new(
        "media.not_accepted",
        "This recording server gives video only to the management server it belongs to: look in \
         its tray app which one that is.",
    )
}

pub(super) fn no_hello() -> ApiError {
    ApiError::new(
        "media.no_hello",
        "The connection has to begin with who it is for, and it did not: load the page again.",
    )
}

pub(super) fn no_tickets() -> ApiError {
    ApiError::new(
        "media.no_tickets",
        "This recording server cannot be reached directly yet: open the page of the management \
         server.",
    )
}

pub(super) fn unknown_camera(sensor: &SensorId) -> ApiError {
    ApiError::new(
        "media.no_camera",
        "This recording server does not have the camera: it was removed, or it belongs to \
         another server. Load the page again.",
    )
    .with("id", sensor.as_str())
}

pub(super) fn not_open(track: u16) -> ApiError {
    let sentence = format!(
        "Nothing was sent, because the track {track} is not open: open it with a camera first."
    );
    ApiError::new("media.track_not_open", sentence).with("track", track.to_string())
}

pub(super) fn too_many_tracks(most: usize) -> ApiError {
    let sentence = format!(
        "No more cameras can be shown, because {most} are open in this page already: close some."
    );
    ApiError::new("media.too_many_tracks", sentence).with("most", most.to_string())
}

#[cfg(test)]
mod tests {
    use bh_archive::PartKind;
    use bh_model::error::is_code;

    use super::*;

    #[test]
    fn what_the_page_sends_is_understood() {
        let open = r#"{"do":"open","track":1,"sensor":"a","stream":"auto","width":640}"#;
        let expected = Ask::Open {
            track: 1,
            sensor: "a".into(),
            stream: Wanted::Auto,
            width: 640,
        };
        assert_eq!(read(open), Ok(expected));
        let play = r#"{"do":"play","req":8,"tracks":[1],"frames":"key","from":"x","direction":"backward"}"#;
        let expected = Ask::Play {
            req: 8,
            tracks: vec![1],
            from: "x".into(),
            direction: Way::Backward,
            frames: Frames::Key,
        };
        assert_eq!(read(play), Ok(expected));
        let parts = r#"{"do":"parts","tracks":[1],"sound":true}"#;
        let expected = Ask::Parts {
            tracks: vec![1],
            sound: true,
            metadata: false,
            from: None,
        };
        assert_eq!(read(parts), Ok(expected));
        let motion = r#"{"do":"motion","tracks":[1],"on":true}"#;
        let expected = Ask::Motion {
            tracks: vec![1],
            on: true,
        };
        assert_eq!(read(motion), Ok(expected));
        let ticket = r#"{"do":"ticket","ticket":"..."}"#;
        assert_eq!(read(ticket), Ok(Ask::Ticket {}));
        for bad in [
            "",
            "{}",
            r#"{"do":"dance"}"#,
            r#"{"do":"open","track":70000}"#,
        ] {
            let why = read(bad).unwrap_err();
            assert_eq!(why.code, "media.bad_message", "{bad}");
        }
    }

    #[test]
    fn an_answer_has_the_form_of_the_page() {
        let end = Say::End { track: 1, req: 2 };
        assert_eq!(text(&end), r#"{"say":"end","track":1,"req":2}"#);
        let error = Say::Error {
            track: None,
            req: None,
            kind: None,
            error: ApiError::new("a.b", "No."),
        };
        let expected = r#"{"say":"error","error":{"code":"a.b","error":"No."}}"#;
        assert_eq!(text(&error), expected);
        let parts = Say::Parts {
            track: 1,
            parts: vec![Part::new(PartKind::Sound, None)],
        };
        let expected = r#"{"say":"parts","track":1,"parts":[{"kind":"sound","codec":null,"sample_rate":null,"channels":null}]}"#;
        assert_eq!(text(&parts), expected);
        let position = Say::Position {
            track: 1,
            req: 2,
            from: None,
            to: None,
            before: None,
            after: None,
            gap: Some(Gap {
                reason: Some("no_motion"),
                from: None,
                to: None,
            }),
            frames: 0,
        };
        assert!(text(&position).contains(r#""gap":{"reason":"no_motion","from":null"#));
    }

    #[test]
    fn every_refusal_has_a_code_and_says_what_to_do() {
        let all = [
            not_ours(),
            no_hello(),
            no_tickets(),
            not_open(1),
            too_many_tracks(9),
        ];
        for why in all {
            assert!(is_code(&why.code), "{why:?}");
            assert!(
                why.error.ends_with('.') && why.error.contains(':'),
                "{why:?}"
            );
        }
    }
}
