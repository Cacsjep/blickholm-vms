//! A stream profile of a camera and its video encoder, the same for both versions of the media
//! service.

use std::time::Duration;

use bh_media::{Codec, PictureSize};

use crate::read::{Node, child, truth, value};
use crate::soap::{Purpose, TT};
use crate::write::element;

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// The camera's name for it in every call.
    pub token: String,
    /// What a person reads.
    pub name: String,
    pub source: Option<VideoSource>,
    /// `None`: the profile carries no video.
    pub encoder: Option<Encoder>,
}

/// Which sensor a profile shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoSource {
    /// The token of the configuration, which is a part of the profile.
    pub configuration: String,
    /// The token of the sensor itself.
    pub sensor: String,
}

/// The settings of one video encoder. `None` where the camera says nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Encoder {
    pub token: String,
    /// The codec in the camera's words.
    pub encoding: String,
    /// `None` for one we do not know.
    pub codec: Option<Codec>,
    pub size: Option<PictureSize>,
    /// Pictures a second.
    pub rate: Option<f32>,
    /// The most it sends, in kbit/s.
    pub bitrate: Option<u32>,
    /// Pictures from one key frame to the next.
    pub gop: Option<u32>,
    /// Whether the camera changes the distance between key frames by itself, and up to which.
    pub dynamic_gop: Option<bool>,
    pub max_gop: Option<u32>,
    pub rest: Rest,
}

/// What is mostly only sent back as it was.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rest {
    pub name: String,
    /// How many profiles the camera says have it.
    pub use_count: u32,
    pub quality: Option<f32>,
    pub constant_bitrate: Option<bool>,
    /// The profile of the codec, such as `High`.
    pub level: Option<String>,
    pub multicast: Option<Multicast>,
    pub session_timeout: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Multicast {
    pub kind: String,
    pub address: String,
    pub port: u16,
    pub ttl: u32,
    pub auto_start: bool,
}

/// What an encoder can be set to, for one codec.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    pub encoding: String,
    pub sizes: Vec<PictureSize>,
    pub rates: Vec<f32>,
    pub gop: Option<(u32, u32)>,
    pub bitrate: Option<(u32, u32)>,
    pub levels: Vec<String>,
    pub dynamic_gop: bool,
}

impl Options {
    pub fn codec(&self) -> Option<Codec> {
        codec(&self.encoding)
    }
}

impl Encoder {
    /// Takes over another codec, with a level the camera lists for it.
    pub fn use_codec(&mut self, options: &Options) {
        self.codec = options.codec();
        self.encoding.clone_from(&options.encoding);
        self.rest.level = options.levels.first().cloned();
    }

    /// What a refusal of these settings is about.
    pub(crate) fn setting(&self) -> Purpose {
        let size = self.size.map(|size| size.to_string()).unwrap_or_default();
        Purpose::Setting {
            setting: "stream.encoder",
            value: format!("{} {size}", self.encoding).trim().to_owned(),
        }
    }

    /// The longest time from one key frame to the next, as far as the settings say it.
    pub fn key_frame_distance(&self) -> Option<Duration> {
        let gop = if self.dynamic_gop == Some(true) {
            self.max_gop?
        } else {
            self.gop?
        };
        let rate = self.rate.filter(|rate| *rate > 0.0)?;
        Duration::try_from_secs_f32(gop as f32 / rate).ok()
    }
}

/// The codec behind a name of ONVIF.
pub(crate) fn codec(encoding: &str) -> Option<Codec> {
    match encoding.to_ascii_uppercase().as_str() {
        "H264" => Some(Codec::H264),
        "H265" => Some(Codec::H265),
        "AV1" => Some(Codec::Av1),
        "JPEG" => Some(Codec::Mjpeg),
        _ => None,
    }
}

/// `Width` and `Height` inside.
pub(crate) fn size(node: Node<'_, '_>) -> Option<PictureSize> {
    PictureSize::new(value(node, "Width")?, value(node, "Height")?).ok()
}

/// `Min` and `Max` inside.
pub(crate) fn range(node: Node<'_, '_>) -> Option<(u32, u32)> {
    let (min, max) = (value(node, "Min")?, value(node, "Max")?);
    (min <= max).then_some((min, max))
}

impl VideoSource {
    pub(crate) fn read(node: Node<'_, '_>) -> Option<Self> {
        let configuration = node.attribute("token")?.to_owned();
        let sensor = value(node, "SourceToken").unwrap_or_else(|| configuration.clone());
        Some(Self {
            configuration,
            sensor,
        })
    }
}

impl Multicast {
    pub(crate) fn read(encoder: Node<'_, '_>) -> Option<Self> {
        let node = child(encoder, TT, "Multicast")?;
        let address = child(node, TT, "Address")?;
        Some(Self {
            kind: value(address, "Type")?,
            address: value(address, "IPv4Address").or_else(|| value(address, "IPv6Address"))?,
            port: value(node, "Port")?,
            ttl: value(node, "TTL")?,
            auto_start: value::<String>(node, "AutoStart")
                .and_then(|text| truth(&text))
                .unwrap_or(false),
        })
    }

    pub(crate) fn write(&self) -> String {
        let field = if self.kind == "IPv6" {
            "tt:IPv6Address"
        } else {
            "tt:IPv4Address"
        };
        format!(
            "<tt:Multicast><tt:Address>{}{}</tt:Address>{}{}{}</tt:Multicast>",
            element("tt:Type", &self.kind),
            element(field, &self.address),
            element("tt:Port", self.port),
            element("tt:TTL", self.ttl),
            element("tt:AutoStart", self.auto_start),
        )
    }
}

/// `Resolution`, as both versions write it.
pub(crate) fn write_size(size: Option<PictureSize>) -> String {
    size.map_or_else(String::new, |size| {
        format!(
            "<tt:Resolution>{}{}</tt:Resolution>",
            element("tt:Width", size.width()),
            element("tt:Height", size.height()),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dynamic_distance_counts_with_its_longest() {
        let mut encoder = Encoder {
            token: String::new(),
            encoding: "H264".to_owned(),
            codec: codec("h264"),
            size: None,
            rate: Some(25.0),
            bitrate: None,
            gop: Some(50),
            dynamic_gop: None,
            max_gop: Some(300),
            rest: Rest::default(),
        };
        assert_eq!(encoder.key_frame_distance(), Some(Duration::from_secs(2)));
        encoder.dynamic_gop = Some(true);
        assert_eq!(encoder.key_frame_distance(), Some(Duration::from_secs(12)));
        encoder.rate = Some(0.0);
        assert_eq!(encoder.key_frame_distance(), None);
    }
}
