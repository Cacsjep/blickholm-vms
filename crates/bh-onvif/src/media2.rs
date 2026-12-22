//! Media2, the media service of Profile T: its questions and answers.

use bh_driver::Transport;

use crate::profile::{
    Encoder, Multicast, Options, Profile, Rest, VideoSource, codec, range, size, write_size,
};
use crate::read::{Node, Read, attribute, child, child_text, children, truth, value};
use crate::soap::{MEDIA2, OPERATOR, Purpose, Question, Service, TT};
use crate::write::{element, escape};

fn ask(name: &'static str, inside: String) -> Question {
    Question::new(Service::Media2, name, inside)
}

fn change(name: &'static str, inside: String) -> Question {
    ask(name, inside).needs(OPERATOR)
}

pub(crate) fn profiles() -> Question {
    ask("GetProfiles", element("q:Type", "All"))
}

pub(crate) fn read_profiles(answer: Node<'_, '_>) -> Read<Vec<Profile>> {
    let read = |node: Node<'_, '_>| {
        let inside = child(node, MEDIA2, "Configurations");
        let part = |name| child(inside?, MEDIA2, name);
        Some(Profile {
            token: node.attribute("token")?.to_owned(),
            name: child_text(node, MEDIA2, "Name").unwrap_or_default(),
            source: part("VideoSource").and_then(VideoSource::read),
            encoder: part("VideoEncoder").and_then(read_encoder),
        })
    };
    Ok(children(answer, MEDIA2, "Profiles")
        .filter_map(read)
        .collect())
}

fn read_encoder(node: Node<'_, '_>) -> Option<Encoder> {
    let encoding: String = value(node, "Encoding")?;
    let control = child(node, TT, "RateControl");
    let flag = |name| truth(&value::<String>(control?, name)?);
    Some(Encoder {
        token: node.attribute("token")?.to_owned(),
        codec: codec(&encoding),
        encoding,
        size: child(node, TT, "Resolution").and_then(size),
        rate: control.and_then(|control| value(control, "FrameRateLimit")),
        gop: attribute(node, "GovLength"),
        dynamic_gop: flag("DynamicGov"),
        max_gop: control.and_then(|control| value(control, "MaxGovLength")),
        rest: Rest {
            name: value(node, "Name").unwrap_or_default(),
            use_count: value(node, "UseCount").unwrap_or(0),
            quality: value(node, "Quality"),
            bitrate: control.and_then(|control| value(control, "BitrateLimit")),
            constant_bitrate: control
                .and_then(|control| control.attribute("ConstantBitRate"))
                .and_then(truth),
            level: node.attribute("Profile").map(str::to_owned),
            multicast: Multicast::read(node),
            session_timeout: None,
        },
    })
}

/// With a profile: those that may go into it. With a token: that one.
pub(crate) fn encoders(token: Option<&str>, profile: Option<&str>) -> Question {
    ask("GetVideoEncoderConfigurations", chosen(token, profile))
}

pub(crate) fn read_encoders(answer: Node<'_, '_>) -> Read<Vec<Encoder>> {
    Ok(children(answer, MEDIA2, "Configurations")
        .filter_map(read_encoder)
        .collect())
}

pub(crate) fn options(token: &str, profile: &str) -> Question {
    let inside = chosen(Some(token), Some(profile));
    ask("GetVideoEncoderConfigurationOptions", inside)
}

fn chosen(token: Option<&str>, profile: Option<&str>) -> String {
    let part = |name, value: Option<&str>| value.map_or_else(String::new, |v| element(name, v));
    part("q:ConfigurationToken", token) + &part("q:ProfileToken", profile)
}

pub(crate) fn read_options(answer: Node<'_, '_>) -> Read<Vec<Options>> {
    let read = |node: Node<'_, '_>| {
        let words =
            |name: &'static str| node.attribute(name).unwrap_or_default().split_whitespace();
        Some(Options {
            encoding: value(node, "Encoding")?,
            sizes: children(node, TT, "ResolutionsAvailable")
                .filter_map(size)
                .collect(),
            rates: words("FrameRatesSupported")
                .filter_map(|rate| rate.parse().ok())
                .filter(|rate: &f32| rate.is_finite() && *rate > 0.0)
                .take(crate::read::MAX_ITEMS)
                .collect(),
            gop: words("GovLengthRange")
                .filter_map(|length| length.parse().ok())
                .fold(None, |range, length: u32| match range {
                    None => Some((length, length)),
                    Some((min, max)) => Some((length.min(min), length.max(max))),
                }),
            bitrate: child(node, TT, "BitrateRange").and_then(range),
            levels: words("ProfilesSupported")
                .take(crate::read::MAX_ITEMS)
                .map(str::to_owned)
                .collect(),
            dynamic_gop: node
                .attribute("DynamicGovSupported")
                .and_then(truth)
                .unwrap_or(false),
        })
    };
    Ok(children(answer, MEDIA2, "Options")
        .filter_map(read)
        .collect())
}

pub(crate) fn set_encoder(encoder: &Encoder) -> Question {
    let rest = &encoder.rest;
    let attribute = |name: &str, value: Option<String>| {
        value.map_or_else(String::new, |value| {
            format!(" {name}=\"{}\"", escape(&value))
        })
    };
    let maybe = |name: &str, value: Option<String>| {
        value.map_or_else(String::new, |value| element(name, value))
    };
    let mut control = String::new();
    // Both limits are demanded inside, so without them the whole part stays away.
    if let (Some(rate), Some(bitrate)) = (encoder.rate, rest.bitrate) {
        control = format!(
            "<tt:RateControl{}>{}{}{}{}</tt:RateControl>",
            attribute(
                "ConstantBitRate",
                rest.constant_bitrate.map(|constant| constant.to_string())
            ),
            element("tt:FrameRateLimit", rate),
            element("tt:BitrateLimit", bitrate),
            maybe(
                "tt:DynamicGov",
                encoder.dynamic_gop.map(|dynamic| dynamic.to_string())
            ),
            maybe(
                "tt:MaxGovLength",
                encoder
                    .max_gop
                    .filter(|_| encoder.dynamic_gop == Some(true))
                    .map(|gop| gop.to_string())
            ),
        );
    }
    let inside = format!(
        "<q:Configuration token=\"{}\"{}{}>{}{}{}{}{control}{}{}</q:Configuration>",
        escape(&encoder.token),
        attribute("GovLength", encoder.gop.map(|gop| gop.to_string())),
        attribute("Profile", rest.level.clone()),
        element("tt:Name", &rest.name),
        element("tt:UseCount", rest.use_count),
        element("tt:Encoding", &encoder.encoding),
        write_size(encoder.size),
        rest.multicast
            .as_ref()
            .map_or_else(String::new, Multicast::write),
        element("tt:Quality", rest.quality.unwrap_or(1.0)),
    );
    change("SetVideoEncoderConfiguration", inside).about(encoder.setting())
}

pub(crate) fn instances(source: &str) -> Question {
    let inside = element("q:ConfigurationToken", source);
    ask("GetVideoEncoderInstances", inside)
}

/// How many encoders run at once for one sensor.
pub(crate) fn read_instances(answer: Node<'_, '_>) -> Read<Option<u32>> {
    Ok(child(answer, MEDIA2, "Info")
        .and_then(|info| child_text(info, MEDIA2, "Total"))
        .and_then(|total| total.parse().ok()))
}

/// A profile that shows this source and has no encoder yet.
pub(crate) fn create_profile(name: &str, source: &str) -> Question {
    let part = configuration("VideoSource", source);
    change("CreateProfile", element("q:Name", name) + &part)
}

fn configuration(kind: &str, token: &str) -> String {
    format!(
        "<q:Configuration>{}{}</q:Configuration>",
        element("q:Type", kind),
        element("q:Token", token)
    )
}

pub(crate) fn read_created(answer: Node<'_, '_>) -> Read<String> {
    child_text(answer, MEDIA2, "Token").ok_or_else(|| "it holds no token".to_owned())
}

pub(crate) fn add_encoder(profile: &str, encoder: &str) -> Question {
    let inside = element("q:ProfileToken", profile) + &configuration("VideoEncoder", encoder);
    change("AddConfiguration", inside).about(Purpose::Profile(profile.to_owned()))
}

pub(crate) fn delete_profile(profile: &str) -> Question {
    change("DeleteProfile", element("q:Token", profile)).about(Purpose::Profile(profile.to_owned()))
}

pub(crate) fn stream_address(profile: &str, transport: Transport) -> Question {
    let protocol = match transport {
        Transport::Udp => "RtspUnicast",
        _ => "RTSP",
    };
    let inside = element("q:Protocol", protocol) + &element("q:ProfileToken", profile);
    ask("GetStreamUri", inside).about(Purpose::Stream {
        profile: profile.to_owned(),
        transport,
    })
}

pub(crate) fn read_stream_address(answer: Node<'_, '_>) -> Read<String> {
    child_text(answer, MEDIA2, "Uri").ok_or_else(|| "it holds no address".to_owned())
}

pub(crate) fn key_frame(profile: &str) -> Question {
    let inside = element("q:ProfileToken", profile);
    change("SetSynchronizationPoint", inside).about(Purpose::KeyFrame {
        profile: profile.to_owned(),
    })
}
