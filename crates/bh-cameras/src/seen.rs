//! What a driver says of a device, in the words of the data model, and back.

use std::num::NonZeroU16;

use bh_driver::{Connected, Description, Known, Part, Sensor, SignIn, StreamFacts, Warning, Way};
use bh_media::Codec;
use bh_model::device::{DeviceSeen, SignInMethod, SignInWay, Unprotected};
use bh_model::id::DeviceId;
use bh_model::name::DisplayName;
use bh_model::number::Pixels;
use bh_model::stream::{self, PictureSize, Profile, StreamKind, StreamOffer};
use bh_model::text::{DeviceText, DriverKey};
use bh_upward::{Seen, SeenSensor, SeenStream};

const NAME: usize = 64;
/// Of one kind for each sensor. Only the first is recorded, a device has an upper end for all its
/// streams, and microphones that name no sensor count for each of them.
const MAX_PARTS: usize = 4;

/// What the driver has to compare the device with.
pub fn known(seen: &DeviceSeen) -> Known {
    Known {
        certificate: seen.certificate.clone(),
        way: seen.way.map(|way| Way {
            encrypted: way.encrypted,
            sign_in: match way.method {
                SignInMethod::None => SignIn::None,
                SignInMethod::Basic => SignIn::Basic,
                SignInMethod::OnvifToken => SignIn::OnvifToken,
                SignInMethod::Digest => SignIn::Digest,
            },
        }),
    }
}

pub fn seen(device: &DeviceId, connected: &Connected, found: Description) -> Seen {
    let text = |text: Option<String>| text.map(|text| DeviceText::new(&text));
    let has = |is: fn(&Warning) -> bool| connected.warnings.iter().any(is);
    let is_single = found.sensors.len() == 1;
    let (microphones, metadata) = (found.microphones, found.metadata);
    let sensors = (1..=u16::MAX).filter_map(NonZeroU16::new);
    Seen {
        device: device.clone(),
        facts: DeviceSeen {
            maker: text(found.maker),
            model: text(found.model),
            firmware: text(found.firmware),
            serial: text(found.serial),
            mac: text(found.mac),
            certificate: connected.certificate.clone(),
            way: Some(SignInWay {
                encrypted: connected.way.encrypted,
                method: match connected.way.sign_in {
                    SignIn::None => SignInMethod::None,
                    SignIn::Basic => SignInMethod::Basic,
                    SignIn::OnvifToken => SignInMethod::OnvifToken,
                    SignIn::Digest => SignInMethod::Digest,
                },
            }),
            open: Unprotected {
                password: has(|one| matches!(one, Warning::OpenPassword { .. })),
                control: has(|one| matches!(one, Warning::OpenControl { .. })),
                video: has(|one| matches!(one, Warning::OpenVideo { .. })),
            },
            // They go beside the facts, and the management server puts them in here.
            notices: Vec::new(),
        },
        sensors: sensors
            .zip(found.sensors)
            .filter_map(|(number, sensor)| {
                let sound = parts(&microphones, StreamKind::Sound, &sensor.key);
                let metadata = parts(&metadata, StreamKind::Metadata, &sensor.key);
                let beside: Vec<SeenStream> = sound.chain(metadata).collect();
                let mut sensor = seen_sensor(number, sensor, is_single)?;
                sensor.streams.extend(beside);
                Some(sensor)
            })
            .collect(),
        notices: Vec::new(),
    }
}

/// `None` when the key is one the data model cannot hold.
fn seen_sensor(number: NonZeroU16, sensor: Sensor, is_single: bool) -> Option<SeenSensor> {
    let key = DriverKey::parse(&sensor.key).ok()?;
    // The only camera of a device is called like the device, and a key is no name.
    let name = (!is_single && sensor.name != sensor.key).then(|| name(&sensor.name));
    Some(SeenSensor {
        number,
        key,
        name: name.flatten(),
        streams: sensor.streams.into_iter().filter_map(seen_stream).collect(),
    })
}

/// Those of one sensor. One that names no sensor belongs to each.
fn parts(parts: &[Part], kind: StreamKind, sensor: &str) -> impl Iterator<Item = SeenStream> {
    let is_here = move |part: &&Part| part.sensor.as_deref().is_none_or(|one| one == sensor);
    // Metadata has only one form, also where the driver does not say it.
    let usual = (kind == StreamKind::Metadata).then_some(stream::Codec::OnvifMetadata);
    let seen = move |part: &Part| {
        Some(SeenStream {
            name: name(&part.name).or_else(|| name(&part.key))?,
            key: DriverKey::parse(&part.key).ok()?,
            kind,
            profile: Profile::Camera,
            offer: StreamOffer {
                codec: part.codec.and_then(codec).or(usual),
                sample_rate: part.sample_rate,
                channels: part.channels,
                ..StreamOffer::default()
            },
        })
    };
    parts
        .iter()
        .filter(is_here)
        .filter_map(seen)
        .take(MAX_PARTS)
}

fn seen_stream(facts: StreamFacts) -> Option<SeenStream> {
    let key = DriverKey::parse(&facts.key).ok()?;
    let profile = match facts.role {
        Some(_) => Profile::Ours,
        None => Profile::Camera,
    };
    Some(SeenStream {
        name: name(&facts.name).or_else(|| name(&facts.key))?,
        key,
        kind: StreamKind::Video,
        profile,
        offer: StreamOffer {
            codec: facts.codec.and_then(codec),
            size: facts.size.and_then(|size| {
                let side = |pixels: u32| Pixels::new(i64::from(pixels)).ok();
                Some(PictureSize {
                    width: side(size.width())?,
                    height: side(size.height())?,
                })
            }),
            rate: facts.rate.filter(|rate| rate.is_finite()),
            gop: facts.gop,
            role: facts.role,
            ..StreamOffer::default()
        },
    })
}

fn name(text: &str) -> Option<DisplayName> {
    let clean = |c: char| if c.is_control() { ' ' } else { c };
    let short: String = text.trim().chars().map(clean).take(NAME).collect();
    DisplayName::parse(&short).ok()
}

fn codec(codec: Codec) -> Option<stream::Codec> {
    match codec {
        Codec::H264 => Some(stream::Codec::H264),
        Codec::H265 => Some(stream::Codec::H265),
        Codec::Av1 => Some(stream::Codec::Av1),
        Codec::Mjpeg => Some(stream::Codec::Mjpeg),
        Codec::Aac => Some(stream::Codec::Aac),
        Codec::Opus => Some(stream::Codec::Opus),
        Codec::G711A => Some(stream::Codec::G711A),
        Codec::G711U => Some(stream::Codec::G711U),
        Codec::OnvifMetadata => Some(stream::Codec::OnvifMetadata),
    }
}

#[cfg(test)]
mod tests {
    use bh_model::fingerprint::Fingerprint;
    use bh_model::stream::StreamRole;

    use super::*;

    fn stream(key: &str, name: &str, role: Option<StreamRole>) -> StreamFacts {
        StreamFacts {
            key: key.into(),
            name: name.into(),
            codec: Some(Codec::H264),
            size: bh_media::PictureSize::new(640, 360).ok(),
            rate: Some(25.0),
            gop: None,
            role,
        }
    }

    #[test]
    fn parts_get_numbers_and_names_people_can_read() {
        let sensor = |key: &str, name: &str| Sensor {
            key: key.into(),
            name: name.into(),
            streams: vec![
                stream("p1", "Gate", Some(StreamRole::Small)),
                stream("p2", "\n", None),
                stream("", "x", None),
                stream("p3", "Blickholm 1 large", None),
            ],
            ptz: false,
        };
        let one = seen_sensor(NonZeroU16::MIN, sensor("a", "Left"), false).unwrap();
        assert_eq!(one.name.unwrap().as_str(), "Left");
        // The third has no key, so nothing can be asked of it.
        assert_eq!(one.streams.len(), 3);
        // The driver says what is ours, not the name.
        assert_eq!(one.streams[0].profile, Profile::Ours);
        assert_eq!(one.streams[0].offer.role, Some(StreamRole::Small));
        assert_eq!(one.streams[2].profile, Profile::Camera);
        assert_eq!(one.streams[2].offer.role, None);
        assert_eq!(one.streams[0].offer.size.unwrap().width.get(), 640);
        assert_eq!(one.streams[1].name.as_str(), "p2");
        for (key, name, is_single) in [("a", "Left", true), ("a", "a", false)] {
            let one = seen_sensor(NonZeroU16::MIN, sensor(key, name), is_single);
            assert_eq!(one.unwrap().name, None);
        }
        assert!(seen_sensor(NonZeroU16::MIN, sensor("\n", "a"), true).is_none());
    }

    #[test]
    fn a_part_is_reported_for_its_sensor() {
        let part = |key: &str, sensor: Option<&str>| Part {
            key: key.into(),
            name: key.into(),
            sensor: sensor.map(str::to_owned),
            codec: Some(Codec::G711U),
            sample_rate: Some(8_000),
            channels: Some(1),
        };
        let all = [
            part("m1", Some("a")),
            part("m2", Some("b")),
            part("m3", None),
        ];
        let of_b: Vec<SeenStream> = parts(&all, StreamKind::Sound, "b").collect();
        let keys: Vec<&str> = of_b.iter().map(|one| one.key.as_str()).collect();
        assert_eq!(keys, ["m2", "m3"]);
        let offer = of_b[0].offer;
        assert_eq!(offer.codec, Some(stream::Codec::G711U));
        assert_eq!((offer.sample_rate, offer.channels), (Some(8_000), Some(1)));
    }

    #[test]
    fn what_was_remembered_is_given_back() {
        let seen = DeviceSeen {
            certificate: Fingerprint::parse(&"ab".repeat(32)).ok(),
            way: Some(SignInWay {
                encrypted: true,
                method: SignInMethod::Digest,
            }),
            ..DeviceSeen::default()
        };
        let known = known(&seen);
        assert_eq!(known.certificate, seen.certificate);
        assert!(known.certificate.is_some());
        let way = known.way.unwrap();
        assert!(way.encrypted && way.sign_in == SignIn::Digest);
    }
}
