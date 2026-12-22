//! What a driver says of a device, in the words of the data model, and back.

use std::num::NonZeroU16;

use bh_driver::{
    CertificateHash, Connected, Description, Known, Sensor, SignIn, StreamFacts, Warning, Way,
};
use bh_media::Codec;
use bh_model::device::{DeviceSeen, SignInMethod, SignInWay, Unprotected};
use bh_model::fingerprint::Fingerprint;
use bh_model::id::DeviceId;
use bh_model::name::DisplayName;
use bh_model::number::Pixels;
use bh_model::stream::{self, PictureSize, Profile, StreamOffer};
use bh_model::text::{DeviceText, DriverKey};

use crate::config::{Seen, SeenSensor, SeenStream};
use crate::hex::{hex, unhex};

/// What the ONVIF driver begins the names of its own stream profiles with.
const OURS: &str = "Blickholm ";
const NAME: usize = 64;

/// What the driver has to compare the device with.
pub(super) fn known(seen: &DeviceSeen) -> Known {
    let certificate = seen.certificate.as_ref().and_then(|known| {
        let bytes = unhex(known.as_str())?;
        CertificateHash::try_from(bytes).ok()
    });
    Known {
        certificate,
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

pub(super) fn seen(device: &DeviceId, connected: &Connected, found: Description) -> Seen {
    let text = |text: Option<String>| text.map(|text| DeviceText::new(&text));
    let has = |is: fn(&Warning) -> bool| connected.warnings.iter().any(is);
    let is_single = found.sensors.len() == 1;
    let sensors = (1..=u16::MAX).filter_map(NonZeroU16::new);
    Seen {
        device: device.clone(),
        facts: DeviceSeen {
            maker: text(found.maker),
            model: text(found.model),
            firmware: text(found.firmware),
            serial: text(found.serial),
            mac: text(found.mac),
            certificate: connected
                .certificate
                .and_then(|hash| Fingerprint::parse(&hex(&hash)).ok()),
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
            .filter_map(|(number, sensor)| seen_sensor(number, sensor, is_single))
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

fn seen_stream(facts: StreamFacts) -> Option<SeenStream> {
    let key = DriverKey::parse(&facts.key).ok()?;
    let profile = if facts.name.starts_with(OURS) {
        Profile::Ours
    } else {
        Profile::Camera
    };
    Some(SeenStream {
        name: name(&facts.name).or_else(|| name(&facts.key))?,
        key,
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
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(key: &str, name: &str) -> StreamFacts {
        StreamFacts {
            key: key.into(),
            name: name.into(),
            codec: Some(Codec::H264),
            size: bh_media::PictureSize::new(640, 360).ok(),
            rate: Some(25.0),
            gop: None,
        }
    }

    #[test]
    fn parts_get_numbers_and_names_people_can_read() {
        let sensor = |key: &str, name: &str| Sensor {
            key: key.into(),
            name: name.into(),
            streams: vec![
                stream("p1", "Blickholm 1 small"),
                stream("p2", "\n"),
                stream("", "x"),
            ],
            ptz: false,
        };
        let one = seen_sensor(NonZeroU16::MIN, sensor("a", "Left"), false).unwrap();
        assert_eq!(one.name.unwrap().as_str(), "Left");
        // The third has no key, so nothing can be asked of it.
        assert_eq!(one.streams.len(), 2);
        assert_eq!(one.streams[0].profile, Profile::Ours);
        assert_eq!(one.streams[0].offer.size.unwrap().width.get(), 640);
        assert_eq!(one.streams[1].name.as_str(), "p2");
        for (key, name, is_single) in [("a", "Left", true), ("a", "a", false)] {
            let one = seen_sensor(NonZeroU16::MIN, sensor(key, name), is_single);
            assert_eq!(one.unwrap().name, None);
        }
        assert!(seen_sensor(NonZeroU16::MIN, sensor("\n", "a"), true).is_none());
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
        assert_eq!(known.certificate, Some([0xab; 32]));
        let way = known.way.unwrap();
        assert!(way.encrypted && way.sign_in == SignIn::Digest);
    }
}
