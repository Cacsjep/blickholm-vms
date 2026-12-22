//! What a camera describes (SDP, RFC 8866): its video, sound, metadata and what else there is.
//! Only the lines we use are read; the rest may be anything.

use std::num::NonZeroU32;

use bh_media::{Codec, Format, StreamConfig};
use bh_rtp::{HeaderBits, base64, config_of, sound_config};

const MAX_TRACKS: usize = 64;
const MAX_FORMATS: usize = 32;
const MAX_NAME: usize = 100;
const VIDEO_RATE: NonZeroU32 = match NonZeroU32::new(90_000) {
    Some(rate) => rate,
    None => NonZeroU32::MIN,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Sound,
    /// ONVIF events and what the camera saw in the picture.
    Metadata,
    Other,
}

/// One of the streams a camera sends together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub kind: TrackKind,
    /// The name of the format as the camera gave it, such as `H264` or `vnd.onvif.metadata`.
    pub encoding: String,
    /// `None` for one we do not know.
    pub codec: Option<Codec>,
    /// Ticks a second of its times.
    pub clock_rate: Option<NonZeroU32>,
    /// Codec, size and parameter sets, when the description holds them. Else they come with the
    /// first key frame.
    pub config: Option<StreamConfig>,
    pub(crate) header_bits: HeaderBits,
    pub(crate) payload_type: u8,
    pub(crate) control: Option<String>,
}

impl Track {
    /// Whether a session can be made of it.
    pub fn is_supported(&self) -> bool {
        self.supported().is_some()
    }

    pub(crate) fn supported(&self) -> Option<(Codec, NonZeroU32)> {
        let codec = self.codec?;
        // Only H.264 and H.265 say in the stream itself how to decode it.
        if !codec.has_units() && self.config.is_none() {
            return None;
        }
        let usual = match self.config.as_ref().map(StreamConfig::format) {
            Some(Format::Sound { rate, .. }) => NonZeroU32::new(rate)?,
            _ => VIDEO_RATE,
        };
        Some((codec, self.clock_rate.unwrap_or(usual)))
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Description {
    pub control: Option<String>,
    pub tracks: Vec<Track>,
}

/// The lines of one `m=` section.
#[derive(Default)]
struct Section<'a> {
    media: &'a str,
    formats: Vec<u8>,
    /// Format and what is said of it, as `rtpmap` and `fmtp` lines hold it.
    maps: Vec<(u8, &'a str)>,
    parameters: Vec<(u8, &'a str)>,
    control: Option<&'a str>,
}

/// `None` when this is no description at all. Without any track it still is one.
pub(crate) fn parse(text: &str) -> Option<Description> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    if !lines.next()?.starts_with("v=") {
        return None;
    }
    let mut control = None;
    let mut sections: Vec<Section<'_>> = Vec::new();
    for line in lines {
        if let Some(media) = line.strip_prefix("m=") {
            if sections.len() == MAX_TRACKS {
                break;
            }
            sections.push(section(media));
        } else if let Some((name, value)) = line
            .strip_prefix("a=")
            .and_then(|attribute| attribute.split_once(':'))
        {
            match (name, sections.last_mut()) {
                ("control", Some(section)) => section.control = Some(value),
                ("control", None) => control = Some(value.to_owned()),
                ("rtpmap", Some(section)) => about_format(&mut section.maps, value),
                ("fmtp", Some(section)) => about_format(&mut section.parameters, value),
                _ => {}
            }
        }
    }
    Some(Description {
        control,
        tracks: sections.iter().filter_map(track).collect(),
    })
}

/// `video 0 RTP/AVP 96 97`
fn section(line: &str) -> Section<'_> {
    let mut words = line.split_ascii_whitespace();
    Section {
        media: words.next().unwrap_or_default(),
        formats: words
            .skip(2)
            .filter_map(|word| word.parse().ok())
            .take(MAX_FORMATS)
            .collect(),
        ..Section::default()
    }
}

/// `96 H264/90000`
fn about_format<'a>(list: &mut Vec<(u8, &'a str)>, value: &'a str) {
    if let Some((format, rest)) = value.trim().split_once(' ')
        && let Ok(format) = format.parse()
        && list.len() < MAX_FORMATS
    {
        list.push((format, rest.trim()));
    }
}

fn find<'a>(list: &[(u8, &'a str)], format: u8) -> Option<&'a str> {
    list.iter()
        .find(|(given, _)| *given == format)
        .map(|(_, value)| *value)
}

fn codec(encoding: &str) -> Option<Codec> {
    Some(match encoding.to_ascii_uppercase().as_str() {
        "H264" => Codec::H264,
        "H265" | "HEVC" => Codec::H265,
        "AV1" => Codec::Av1,
        "JPEG" => Codec::Mjpeg,
        "MPEG4-GENERIC" => Codec::Aac,
        "OPUS" => Codec::Opus,
        "PCMA" => Codec::G711A,
        "PCMU" => Codec::G711U,
        "VND.ONVIF.METADATA" => Codec::OnvifMetadata,
        _ => return None,
    })
}

/// Of several formats the first one we know. `None` for a section without a format.
fn track(section: &Section<'_>) -> Option<Track> {
    let known = |format: &u8| {
        let (encoding, rate, channels) = match find(&section.maps, *format) {
            Some(map) => {
                let mut parts = map.split('/');
                let encoding = parts.next().unwrap_or_default();
                (encoding, parts.next(), parts.next())
            }
            // These numbers have a fixed meaning and may come without a line of their own.
            None => match format {
                0 => ("PCMU", Some("8000"), None),
                8 => ("PCMA", Some("8000"), None),
                26 => ("JPEG", Some("90000"), None),
                _ => ("", None, None),
            },
        };
        let rate = rate.and_then(|rate| rate.trim().parse().ok());
        let channels = channels.and_then(|channels| channels.trim().parse().ok());
        (*format, encoding, rate, channels)
    };
    let mut formats = section.formats.iter().map(known);
    let first = formats.next()?;
    let (payload_type, encoding, clock_rate, channels) = std::iter::once(first)
        .chain(formats)
        .find(|(_, encoding, ..)| codec(encoding).is_some())
        .unwrap_or(first);
    let codec = codec(encoding);
    let parameters = find(&section.parameters, payload_type).unwrap_or_default();
    Some(Track {
        kind: match section.media {
            "video" => TrackKind::Video,
            "audio" => TrackKind::Sound,
            "application" => TrackKind::Metadata,
            _ => TrackKind::Other,
        },
        encoding: encoding.chars().take(MAX_NAME).collect(),
        codec,
        clock_rate,
        config: codec.and_then(|codec| config(codec, clock_rate, channels, parameters)),
        header_bits: header_bits(parameters),
        payload_type,
        control: section.control.map(str::to_owned),
    })
}

/// Name and value of each part of a `fmtp` line.
fn parts(parameters: &str) -> impl Iterator<Item = (&str, &str)> {
    let parts = parameters.split(';');
    parts
        .filter_map(|part| part.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
}

fn part<'a>(parameters: &'a str, wanted: &str) -> Option<&'a str> {
    parts(parameters)
        .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
        .map(|(_, value)| value)
}

fn config(
    codec: Codec,
    rate: Option<NonZeroU32>,
    channels: Option<u8>,
    parameters: &str,
) -> Option<StreamConfig> {
    match codec {
        Codec::H264 | Codec::H265 => config_of(codec, &parameter_sets(parameters)),
        Codec::OnvifMetadata => StreamConfig::new(codec, Format::Data, Vec::new()).ok(),
        _ => sound_config(codec, rate, channels, part(parameters, "config")),
    }
}

/// Which is which is read from the sets themselves.
fn parameter_sets(parameters: &str) -> Vec<Vec<u8>> {
    const NAMES: [&str; 4] = [
        "sprop-parameter-sets",
        "sprop-vps",
        "sprop-sps",
        "sprop-pps",
    ];
    parts(parameters)
        .filter(|(name, _)| NAMES.iter().any(|known| name.eq_ignore_ascii_case(known)))
        .flat_map(|(_, value)| value.split(','))
        .filter_map(base64::decode)
        .collect()
}

/// Of AAC. A camera that does not say it means the usual mode.
fn header_bits(parameters: &str) -> HeaderBits {
    let number = |name| part(parameters, name).and_then(|value| value.parse().ok());
    match number("sizelength") {
        Some(size) => HeaderBits {
            size,
            index: number("indexlength").unwrap_or(0),
            delta: number("indexdeltalength").unwrap_or(0),
        },
        None => HeaderBits::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_rtp::testing::{H264_PPS, H265_SPS, h264_sps};

    fn sizes(track: &Track) -> Option<String> {
        match track.config.as_ref()?.format() {
            Format::Picture(size) => Some(size.to_string()),
            Format::Sound { .. } | Format::Data => None,
        }
    }

    #[test]
    fn a_camera_with_everything() {
        let sets = format!(
            "{},{}",
            base64::encode(&h264_sps(1920, 1080)),
            base64::encode(&H264_PPS)
        );
        let text = format!(
            "v=0\r\no=- 1 1 IN IP4 192.0.2.20\r\ns=Session\r\nt=0 0\r\na=control:*\r\n\
             m=video 0 RTP/AVP 96\r\nc=IN IP4 0.0.0.0\r\na=rtpmap:96 H264/90000\r\n\
             a=fmtp:96 packetization-mode=1; profile-level-id=42001e; sprop-parameter-sets={sets}\r\n\
             a=control:rtsp://192.0.2.20/a/stream=0\r\n\
             m=audio 0 RTP/AVP 0\r\na=control:stream=1\r\n\
             m=application 0 RTP/AVP 98\r\na=rtpmap:98 vnd.onvif.metadata/90000\r\n"
        );
        let found = parse(&text).unwrap();
        assert_eq!(found.control.as_deref(), Some("*"));
        let [video, sound, metadata] = found.tracks.as_slice() else {
            panic!("{found:?}");
        };
        assert_eq!(video.kind, TrackKind::Video);
        assert_eq!(video.codec, Some(Codec::H264));
        assert_eq!(video.payload_type, 96);
        assert_eq!(sizes(video).unwrap(), "1920 x 1080");
        assert_eq!(
            video.control.as_deref(),
            Some("rtsp://192.0.2.20/a/stream=0")
        );
        assert!(video.is_supported());
        assert_eq!(
            (sound.kind, sound.codec),
            (TrackKind::Sound, Some(Codec::G711U))
        );
        assert_eq!(sound.clock_rate.map(NonZeroU32::get), Some(8_000));
        assert_eq!(metadata.kind, TrackKind::Metadata);
        assert_eq!(metadata.encoding, "vnd.onvif.metadata");
        assert_eq!(metadata.codec, Some(Codec::OnvifMetadata));
        assert!(sound.is_supported() && metadata.is_supported());
    }

    #[test]
    fn h265_with_its_three_sets() {
        let text = format!(
            "v=0\nm=video 0 RTP/AVP 97 96\na=rtpmap:97 private/90000\na=rtpmap:96 h265/90000\n\
             a=fmtp:96 sprop-vps={};sprop-sps={}; sprop-pps={}\n",
            base64::encode(&[0x40, 1, 2]),
            base64::encode(&H265_SPS),
            base64::encode(&[0x44, 1, 2]),
        );
        let track = parse(&text).unwrap().tracks.remove(0);
        assert_eq!((track.codec, track.payload_type), (Some(Codec::H265), 96));
        assert_eq!(sizes(&track).unwrap(), "1280 x 720");
    }

    #[test]
    fn sound_says_how_to_decode_it() {
        let read = |lines: &str| {
            let text = format!("v=0\nm=audio 0 RTP/AVP 97\n{lines}");
            parse(&text).unwrap().tracks.remove(0)
        };
        let aac = read(
            "a=rtpmap:97 mpeg4-generic/16000/1\na=fmtp:97 streamtype=5; mode=AAC-hbr; \
             config=1408; SizeLength=6; IndexLength=2; IndexDeltaLength=2\n",
        );
        let format = aac.config.as_ref().unwrap().format();
        let (rate, channels) = (16_000, 1);
        assert_eq!(format, Format::Sound { rate, channels });
        assert_eq!((aac.header_bits.size, aac.header_bits.delta), (6, 2));
        assert!(aac.is_supported());
        // Without its configuration nobody can decode it.
        assert!(!read("a=rtpmap:97 mpeg4-generic/16000/1\n").is_supported());
        assert!(read("a=rtpmap:97 opus/48000/2\n").is_supported());
        let unknown = read("a=rtpmap:97 G726-32/8000\n");
        assert_eq!((unknown.codec, unknown.is_supported()), (None, false));
        // The motion pictures nobody unpacks yet.
        let text = "v=0\nm=video 0 RTP/AVP 26\n";
        assert!(!parse(text).unwrap().tracks[0].is_supported());
    }

    #[test]
    fn odd_descriptions() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("<html>"), None);
        assert_eq!(parse("v=0").unwrap(), Description::default());
        for text in [
            "v=0\nm=\nm=video\nm=video 0 RTP/AVP\nm=video 0 RTP/AVP x 999",
            "v=0\na=\na=:\na=rtpmap:96 H264\na=control",
        ] {
            assert!(parse(text).unwrap().tracks.is_empty(), "{text}");
        }
        let text = "v=0\nm=video 0 RTP/AVP 96\na=rtpmap:96 H264/0\na=rtpmap:\na=rtpmap:96\n\
             a=fmtp:96 sprop-parameter-sets=Z0,!!,;=;x";
        let track = parse(text).unwrap().tracks.remove(0);
        assert_eq!((track.clock_rate, track.config.as_ref()), (None, None));
        assert_eq!(track.supported(), Some((Codec::H264, VIDEO_RATE)));
        let many = format!("v=0\n{}", "m=video 0 RTP/AVP 26\n".repeat(1000));
        assert_eq!(parse(&many).unwrap().tracks.len(), MAX_TRACKS);
    }
}
