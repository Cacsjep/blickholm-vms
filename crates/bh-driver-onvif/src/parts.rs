//! What a profile may carry beside its video, and putting it into a profile of our own.

use bh_driver::Part;
use bh_onvif::{Camera, Element, Failure, OPERATOR, Service, USER, element};

use crate::carried::{carried, media};
use crate::keys;

/// A camera has no more of one kind that we would show.
const MAX_PARTS: usize = 64;

/// One thing a profile may carry, and its calls.
pub(crate) struct Kind {
    /// In the newer service.
    pub name: &'static str,
    ask: &'static str,
    /// In the older service only this call knows which of them fit a profile.
    ask_fitting: &'static str,
    add: &'static str,
}

/// In the order in which they are added: an encoder of sound needs its source first.
static SOUND: [Kind; 2] = [
    Kind {
        name: "AudioSource",
        ask: "GetAudioSourceConfigurations",
        ask_fitting: "GetCompatibleAudioSourceConfigurations",
        add: "AddAudioSourceConfiguration",
    },
    Kind {
        name: "AudioEncoder",
        ask: "GetAudioEncoderConfigurations",
        ask_fitting: "GetCompatibleAudioEncoderConfigurations",
        add: "AddAudioEncoderConfiguration",
    },
];

pub(crate) static METADATA: Kind = Kind {
    name: "Metadata",
    ask: "GetMetadataConfigurations",
    ask_fitting: "GetCompatibleMetadataConfigurations",
    add: "AddMetadataConfiguration",
};

/// What the camera sees in the picture, as a part of the metadata.
pub(crate) static ANALYTICS: Kind = Kind {
    name: "Analytics",
    ask: "GetAnalyticsConfigurations",
    ask_fitting: "GetCompatibleVideoAnalyticsConfigurations",
    add: "AddVideoAnalyticsConfiguration",
};

/// They are listed; playing on them needs a session that sends.
pub(crate) async fn speakers(camera: &Camera) -> Result<Vec<Part>, Failure> {
    let ask = "GetAudioOutputConfigurations";
    let answer = camera.call(media(camera), ask, String::new(), USER).await?;
    Ok(read(&answer, keys::SPEAKER, "OutputToken", None))
}

/// `token`: the element that names the part itself. `usual`: for one the camera has no name for.
pub(crate) fn read(answer: &Element, kind: &str, token: &str, usual: Option<&str>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for configuration in answer.all("Configurations").take(MAX_PARTS) {
        let name = configuration.value("Name");
        let name = name.filter(|name| !name.trim().is_empty()).or(usual);
        let part = configuration
            .value(token)
            .and_then(|token| keys::part(kind, token, name));
        // Several configurations may stand for the same microphone.
        parts.extend(part.filter(|part| parts.iter().all(|known| known.key != part.key)));
    }
    parts
}

/// Puts sound into profiles that are ours, so their streams carry it. Only what a profile lacks
/// is added, and no configuration is changed, because others may use it too.
pub(crate) async fn complete(camera: &Camera, ours: &[&str]) -> Result<(), Failure> {
    let all = match carried(camera).await {
        Err(failure) if failure.is_answer() => return Ok(()),
        all => all?,
    };
    for profile in all
        .iter()
        .filter(|one| ours.contains(&one.profile.as_str()))
    {
        for kind in SOUND.iter().filter(|kind| !profile.has(kind.name)) {
            add(camera, &profile.profile, kind).await?;
        }
    }
    Ok(())
}

/// The first that fits. What the camera refuses is left out: the rest works all the same.
pub(crate) async fn add(camera: &Camera, profile: &str, kind: &Kind) -> Result<(), Failure> {
    let adding = async {
        let fitting = fitting(camera, profile, kind).await?;
        match fitting.iter().find_map(|one| one.attribute("token")) {
            Some(token) => put(camera, profile, kind, token).await,
            None => Ok(()),
        }
    };
    match adding.await {
        Err(failure) if failure.is_answer() => {
            bh_log::info!(
                "{}: {} was not added to the profile {profile}: {failure}",
                camera.host(),
                kind.name
            );
            Ok(())
        }
        added => added,
    }
}

/// The configurations that may go into a profile.
pub(crate) async fn fitting(
    camera: &Camera,
    profile: &str,
    kind: &Kind,
) -> Result<Vec<Element>, Failure> {
    let service = media(camera);
    let ask = match service {
        Service::Media1 => kind.ask_fitting,
        _ => kind.ask,
    };
    let inside = element("q:ProfileToken", profile);
    let answer = camera.call(service, ask, inside, USER).await?;
    Ok(answer.all("Configurations").cloned().collect())
}

pub(crate) async fn put(
    camera: &Camera,
    profile: &str,
    kind: &Kind,
    token: &str,
) -> Result<(), Failure> {
    let service = media(camera);
    let (call, inside) = if service == Service::Media1 {
        (kind.add, element("q:ConfigurationToken", token))
    } else {
        let inside = element("q:Type", kind.name) + &element("q:Token", token);
        let inside = format!("<q:Configuration>{inside}</q:Configuration>");
        ("AddConfiguration", inside)
    };
    let inside = element("q:ProfileToken", profile) + &inside;
    camera.call(service, call, inside, OPERATOR).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_microphone_is_listed_once() {
        let answer = Element::parse(
            b"<r><Configurations token='c1'><Name>Mic</Name><SourceToken>0</SourceToken>\
              </Configurations><Configurations token='c2'><SourceToken>0</SourceToken>\
              </Configurations><Configurations token='c3'><SourceToken>1</SourceToken>\
              </Configurations><Configurations token='c4'/></r>",
        );
        let answer = answer.unwrap();
        let found = read(&answer, keys::MICROPHONE, "SourceToken", Some("Microphone"));
        let shown: Vec<(&str, &str)> = found
            .iter()
            .map(|part| (part.key.as_str(), part.name.as_str()))
            .collect();
        assert_eq!(
            shown,
            [("microphone:0", "Mic"), ("microphone:1", "Microphone")]
        );
    }
}
