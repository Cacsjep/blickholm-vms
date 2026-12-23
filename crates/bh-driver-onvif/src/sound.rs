//! The microphones of a camera, and how it sends their sound.

use bh_driver::Part;
use bh_media::Codec;
use bh_onvif::{Camera, Element, Failure, Service, USER};

use crate::carried::{Carried, carried, media};
use crate::device::lenient;
use crate::{keys, parts};

pub(crate) async fn microphones(camera: &Camera) -> Result<Vec<Part>, Failure> {
    let ask = "GetAudioSourceConfigurations";
    let answer = camera.call(media(camera), ask, String::new(), USER).await?;
    let mut found = parts::read(&answer, keys::MICROPHONE, "SourceToken", Some("Microphone"));
    if found.is_empty() {
        return Ok(found);
    }
    let profiles = lenient(carried(camera).await)?;
    // Only the older service tells the channels.
    let ask = "GetAudioSources";
    let sources = if camera.has(Service::Media1) {
        let answer = camera.call(Service::Media1, ask, String::new(), USER);
        lenient(answer.await.map(|answer| vec![answer]))?
    } else {
        Vec::new()
    };
    for part in &mut found {
        tell(part, &profiles, sources.first());
    }
    Ok(found)
}

fn tell(part: &mut Part, profiles: &[Carried], sources: Option<&Element>) {
    let token = part.key.strip_prefix(keys::MICROPHONE).unwrap_or_default();
    let mut sources = sources.into_iter().flat_map(|all| all.all("AudioSources"));
    let source = sources.find(|one| one.attribute("token") == Some(token));
    part.channels = source.and_then(|one| one.value("Channels")?.parse().ok());
    let hearing: Vec<&Carried> = profiles.iter().filter(|one| one.hears(token)).collect();
    let mut sensors = hearing.iter().filter_map(|one| one.sensor());
    if let Some(first) = sensors.next()
        && sensors.all(|one| one == first)
    {
        part.sensor = Some(keys::key(keys::SENSOR, first));
    }
    // The first that carries it is the one that is opened for it.
    let Some(encoder) = hearing.iter().find_map(|one| one.part("AudioEncoder")) else {
        return;
    };
    part.codec = encoder.value("Encoding").and_then(codec);
    part.sample_rate = encoder.value("SampleRate").and_then(hertz);
    if matches!(part.codec, Some(Codec::G711A | Codec::G711U)) {
        part.sample_rate = part.sample_rate.or(Some(8000));
        part.channels = Some(1);
    }
}

/// The older service has names of its own, the newer one those of RTP. Without a word about it
/// G.711 is that with the u-law.
fn codec(encoding: &str) -> Option<Codec> {
    match encoding.to_ascii_uppercase().as_str() {
        "G711" | "PCMU" => Some(Codec::G711U),
        "PCMA" => Some(Codec::G711A),
        "AAC" | "MP4A-LATM" | "MPEG4-GENERIC" => Some(Codec::Aac),
        "OPUS" => Some(Codec::Opus),
        _ => None,
    }
}

/// It is told in whole kHz, so 44 stands for 44,100. Some cameras tell hertz all the same.
fn hertz(rate: &str) -> Option<u32> {
    match rate.parse::<u32>().ok()? {
        0 => None,
        11 => Some(11_025),
        22 => Some(22_050),
        44 => Some(44_100),
        rate if rate < 1000 => rate.checked_mul(1000),
        rate => Some(rate),
    }
}
