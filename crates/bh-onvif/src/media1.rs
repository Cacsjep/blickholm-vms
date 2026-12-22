//! Media, the older media service of Profile S: its questions and answers. It knows no H.265.

use bh_driver::Transport;

use crate::profile::{
    Encoder, Multicast, Options, Profile, Rest, VideoSource, codec, range, size, write_size,
};
use crate::read::{Node, Read, child, child_text, children, value};
use crate::soap::{MEDIA1, OPERATOR, Purpose, Question, Service, TT};
use crate::write::{element, escape};

/// No camera makes more pictures a second; a range beyond it is cut.
const MAX_RATE: u32 = 240;

fn ask(name: &'static str, inside: String) -> Question {
    Question::new(Service::Media1, name, inside)
}

fn change(name: &'static str, inside: String) -> Question {
    ask(name, inside).needs(OPERATOR)
}

pub(crate) fn profiles() -> Question {
    ask("GetProfiles", String::new())
}

pub(crate) fn read_profiles(answer: Node<'_, '_>) -> Read<Vec<Profile>> {
    let read = |node: Node<'_, '_>| {
        let part = |name| child(node, TT, name);
        Some(Profile {
            token: node.attribute("token")?.to_owned(),
            name: value(node, "Name").unwrap_or_default(),
            source: part("VideoSourceConfiguration").and_then(VideoSource::read),
            encoder: part("VideoEncoderConfiguration").and_then(read_one),
        })
    };
    Ok(children(answer, MEDIA1, "Profiles")
        .filter_map(read)
        .collect())
}

fn read_one(node: Node<'_, '_>) -> Option<Encoder> {
    let encoding: String = value(node, "Encoding")?;
    let control = child(node, TT, "RateControl");
    let own = child(node, TT, &encoding);
    // Only each n-th picture is encoded.
    let interval = control
        .and_then(|control| value::<f32>(control, "EncodingInterval"))
        .filter(|interval| *interval >= 1.0)
        .unwrap_or(1.0);
    Some(Encoder {
        token: node.attribute("token")?.to_owned(),
        codec: codec(&encoding),
        size: child(node, TT, "Resolution").and_then(size),
        rate: control
            .and_then(|control| value::<f32>(control, "FrameRateLimit"))
            .map(|rate| rate / interval),
        gop: own.and_then(|own| value(own, "GovLength")),
        dynamic_gop: None,
        max_gop: None,
        rest: Rest {
            name: value(node, "Name").unwrap_or_default(),
            use_count: value(node, "UseCount").unwrap_or(0),
            quality: value(node, "Quality"),
            bitrate: control.and_then(|control| value(control, "BitrateLimit")),
            constant_bitrate: None,
            level: own.and_then(|own| value(own, "H264Profile")),
            multicast: Multicast::read(node),
            session_timeout: value(node, "SessionTimeout"),
        },
        encoding,
    })
}

/// Those that may go into this profile.
pub(crate) fn encoders(profile: &str) -> Question {
    let inside = element("q:ProfileToken", profile);
    ask("GetCompatibleVideoEncoderConfigurations", inside)
}

pub(crate) fn read_encoders(answer: Node<'_, '_>) -> Read<Vec<Encoder>> {
    Ok(children(answer, MEDIA1, "Configurations")
        .filter_map(read_one)
        .collect())
}

pub(crate) fn encoder(token: &str) -> Question {
    let inside = element("q:ConfigurationToken", token);
    ask("GetVideoEncoderConfiguration", inside)
}

/// A list of one, as the other version answers.
pub(crate) fn read_encoder(answer: Node<'_, '_>) -> Read<Vec<Encoder>> {
    Ok(child(answer, MEDIA1, "Configuration")
        .and_then(read_one)
        .into_iter()
        .collect())
}

pub(crate) fn options(token: &str, profile: &str) -> Question {
    let inside = element("q:ConfigurationToken", token) + &element("q:ProfileToken", profile);
    ask("GetVideoEncoderConfigurationOptions", inside)
}

/// Only H.264: this service has nothing better.
pub(crate) fn read_options(answer: Node<'_, '_>) -> Read<Vec<Options>> {
    let read = |all: Node<'_, '_>| {
        let h264 = child(all, TT, "H264")?;
        let newer = child(all, TT, "Extension").and_then(|more| child(more, TT, "H264"));
        let (min, max) = child(h264, TT, "FrameRateRange")
            .and_then(range)
            .unwrap_or((1, 0));
        Some(Options {
            encoding: "H264".to_owned(),
            sizes: children(h264, TT, "ResolutionsAvailable")
                .filter_map(size)
                .collect(),
            rates: (min.max(1)..=max.min(MAX_RATE))
                .map(|rate| rate as f32)
                .collect(),
            gop: child(h264, TT, "GovLengthRange").and_then(range),
            bitrate: newer
                .and_then(|newer| child(newer, TT, "BitrateRange"))
                .and_then(range),
            levels: children(h264, TT, "H264ProfilesSupported")
                .filter_map(crate::read::text)
                .collect(),
            dynamic_gop: false,
        })
    };
    Ok(child(answer, MEDIA1, "Options")
        .and_then(read)
        .into_iter()
        .collect())
}

pub(crate) fn set_encoder(encoder: &Encoder) -> Question {
    let rest = &encoder.rest;
    let mut control = String::new();
    if let (Some(rate), Some(bitrate)) = (encoder.rate, rest.bitrate) {
        control = format!(
            "<tt:RateControl>{}{}{}</tt:RateControl>",
            element("tt:FrameRateLimit", rate.round()),
            element("tt:EncodingInterval", 1),
            element("tt:BitrateLimit", bitrate),
        );
    }
    let mut own = String::new();
    if let (Some(gop), "H264") = (encoder.gop, encoder.encoding.as_str()) {
        own = format!(
            "<tt:H264>{}{}</tt:H264>",
            element("tt:GovLength", gop),
            element("tt:H264Profile", rest.level.as_deref().unwrap_or("Main")),
        );
    }
    // Both are demanded here, so what the device did not say is written as "none".
    let multicast = rest.multicast.clone().unwrap_or_else(|| Multicast {
        kind: "IPv4".to_owned(),
        address: "0.0.0.0".to_owned(),
        port: 0,
        ttl: 1,
        auto_start: false,
    });
    let timeout = rest.session_timeout.as_deref().unwrap_or("PT60S");
    let inside = format!(
        "<q:Configuration token=\"{}\">{}{}{}{}{}{control}{own}{}{}</q:Configuration>{}",
        escape(&encoder.token),
        element("tt:Name", &rest.name),
        element("tt:UseCount", rest.use_count),
        element("tt:Encoding", &encoder.encoding),
        write_size(encoder.size),
        element("tt:Quality", rest.quality.unwrap_or(1.0)),
        multicast.write(),
        element("tt:SessionTimeout", timeout),
        element("q:ForcePersistence", true),
    );
    change("SetVideoEncoderConfiguration", inside).about(encoder.setting())
}

pub(crate) fn instances(source: &str) -> Question {
    let inside = element("q:ConfigurationToken", source);
    ask("GetGuaranteedNumberOfVideoEncoderInstances", inside)
}

pub(crate) fn read_instances(answer: Node<'_, '_>) -> Read<Option<u32>> {
    Ok(child_text(answer, MEDIA1, "TotalNumber").and_then(|total| total.parse().ok()))
}

/// An empty profile.
pub(crate) fn create_profile(name: &str) -> Question {
    change("CreateProfile", element("q:Name", name))
}

pub(crate) fn read_created(answer: Node<'_, '_>) -> Read<String> {
    child(answer, MEDIA1, "Profile")
        .and_then(|profile| profile.attribute("token"))
        .map(str::to_owned)
        .ok_or_else(|| "it holds no token".to_owned())
}

pub(crate) fn add_source(profile: &str, source: &str) -> Question {
    add("AddVideoSourceConfiguration", profile, source)
}

pub(crate) fn add_encoder(profile: &str, encoder: &str) -> Question {
    add("AddVideoEncoderConfiguration", profile, encoder)
}

fn add(name: &'static str, profile: &str, token: &str) -> Question {
    let inside = element("q:ProfileToken", profile) + &element("q:ConfigurationToken", token);
    change(name, inside).about(Purpose::Profile(profile.to_owned()))
}

pub(crate) fn delete_profile(profile: &str) -> Question {
    change("DeleteProfile", element("q:ProfileToken", profile))
        .about(Purpose::Profile(profile.to_owned()))
}

pub(crate) fn stream_address(profile: &str, transport: Transport) -> Question {
    let protocol = match transport {
        Transport::Udp => "UDP",
        _ => "RTSP",
    };
    let inside = format!(
        "<q:StreamSetup>{}<tt:Transport>{}</tt:Transport></q:StreamSetup>{}",
        element("tt:Stream", "RTP-Unicast"),
        element("tt:Protocol", protocol),
        element("q:ProfileToken", profile),
    );
    ask("GetStreamUri", inside).about(Purpose::Stream {
        profile: profile.to_owned(),
        transport,
    })
}

pub(crate) fn read_stream_address(answer: Node<'_, '_>) -> Read<String> {
    child(answer, MEDIA1, "MediaUri")
        .and_then(|found| value(found, "Uri"))
        .ok_or_else(|| "it holds no address".to_owned())
}

pub(crate) fn key_frame(profile: &str) -> Question {
    let inside = element("q:ProfileToken", profile);
    change("SetSynchronizationPoint", inside).about(Purpose::KeyFrame {
        profile: profile.to_owned(),
    })
}
