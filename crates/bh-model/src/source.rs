//! The ways video comes in and goes out, named from the start so that none is bolted on later.

use serde::{Deserialize, Serialize};

/// Where video or data comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A device found and set up over ONVIF.
    Onvif,
    /// Any stream given by its RTSP address.
    Rtsp,
    /// A sender that pushes its stream to us over RTMP.
    RtmpIn,
    /// Data of another system.
    External,
}

/// Where video goes to, besides our own clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    /// A stream others fetch from us over RTSP.
    RtspOut,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_kinds_go_through_json_by_their_names() {
        let kinds = [
            (SourceKind::Onvif, "\"onvif\""),
            (SourceKind::Rtsp, "\"rtsp\""),
            (SourceKind::RtmpIn, "\"rtmp_in\""),
            (SourceKind::External, "\"external\""),
        ];
        for (kind, json) in kinds {
            assert_eq!(serde_json::to_string(&kind).unwrap(), json);
            assert_eq!(serde_json::from_str::<SourceKind>(json).unwrap(), kind);
        }
        assert!(serde_json::from_str::<SourceKind>("\"RtmpIn\"").is_err());
    }

    #[test]
    fn output_kinds_go_through_json_by_their_names() {
        let json = serde_json::to_string(&OutputKind::RtspOut).unwrap();
        assert_eq!(json, "\"rtsp_out\"");
        let back = serde_json::from_str::<OutputKind>(&json).unwrap();
        assert_eq!(back, OutputKind::RtspOut);
        assert!(serde_json::from_str::<OutputKind>("\"rtsp\"").is_err());
    }
}
