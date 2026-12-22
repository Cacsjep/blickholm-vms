//! Sound and metadata: what the camera has, and putting it into a profile of our own.

use bh_driver::Part;
use bh_onvif::{Camera, Element, Failure, OPERATOR, Service, USER, element};

use crate::carried::{Carried, carried, media};
use crate::keys;

/// A camera has no more of one kind that we would show.
const MAX_PARTS: usize = 64;

/// One thing a profile may carry, and its calls.
struct Kind {
    /// In the newer service.
    name: &'static str,
    ask: &'static str,
    /// In the older service only this call knows which of them fit a profile.
    ask_fitting: &'static str,
    add: &'static str,
}

/// In the order in which they are added: an encoder of sound needs its source first.
static KINDS: [Kind; 3] = [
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
    Kind {
        name: "Metadata",
        ask: "GetMetadataConfigurations",
        ask_fitting: "GetCompatibleMetadataConfigurations",
        add: "AddMetadataConfiguration",
    },
];

pub(crate) async fn microphones(camera: &Camera) -> Result<Vec<Part>, Failure> {
    let ask = "GetAudioSourceConfigurations";
    parts(camera, ask, keys::MICROPHONE, Some("SourceToken")).await
}

/// They are listed; playing on them needs a session that sends.
pub(crate) async fn speakers(camera: &Camera) -> Result<Vec<Part>, Failure> {
    let ask = "GetAudioOutputConfigurations";
    parts(camera, ask, keys::SPEAKER, Some("OutputToken")).await
}

pub(crate) async fn metadata(camera: &Camera) -> Result<Vec<Part>, Failure> {
    parts(camera, "GetMetadataConfigurations", keys::METADATA, None).await
}

/// `token`: the element that names the part itself. `None`: the configuration is the part.
async fn parts(
    camera: &Camera,
    ask: &'static str,
    kind: &str,
    token: Option<&str>,
) -> Result<Vec<Part>, Failure> {
    let answer = camera.call(media(camera), ask, String::new(), USER).await?;
    Ok(read(&answer, kind, token))
}

fn read(answer: &Element, kind: &str, token: Option<&str>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for configuration in answer.all("Configurations").take(MAX_PARTS) {
        let named = match token {
            Some(name) => configuration.value(name),
            None => configuration.attribute("token"),
        };
        let part = named.and_then(|named| keys::part(kind, named, configuration.value("Name")));
        // Several configurations may stand for the same microphone.
        parts.extend(part.filter(|part| parts.iter().all(|known| known.key != part.key)));
    }
    parts
}

/// Puts sound and metadata into profiles that are ours, so their streams carry them. Only what
/// a profile lacks is added, and no configuration is changed, because others may use it too.
/// What the camera refuses is left out: the video works all the same.
pub(crate) async fn complete(camera: &Camera, ours: &[&str]) -> Result<(), Failure> {
    let all = match carried(camera).await {
        Err(failure) if failure.is_answer() => return Ok(()),
        all => all?,
    };
    for profile in all
        .iter()
        .filter(|one| ours.contains(&one.profile.as_str()))
    {
        for kind in KINDS.iter().filter(|kind| !profile.has(kind.name)) {
            match add(camera, profile, kind).await {
                Ok(()) => {}
                Err(failure) if failure.is_answer() => bh_log::info!(
                    "{}: {} was not added to the profile {}: {failure}",
                    camera.host(),
                    kind.name,
                    profile.profile
                ),
                Err(failure) => return Err(failure),
            }
        }
    }
    Ok(())
}

async fn add(camera: &Camera, profile: &Carried, kind: &Kind) -> Result<(), Failure> {
    let service = media(camera);
    let older = service == Service::Media1;
    let ask = if older { kind.ask_fitting } else { kind.ask };
    let named = element("q:ProfileToken", &profile.profile);
    let fitting = camera.call(service, ask, named.clone(), USER).await?;
    let mut fitting = fitting.all("Configurations");
    let Some(token) = fitting.find_map(|one| one.attribute("token")) else {
        return Ok(());
    };
    let (call, inside) = if older {
        (kind.add, element("q:ConfigurationToken", token))
    } else {
        let inside = element("q:Type", kind.name) + &element("q:Token", token);
        let inside = format!("<q:Configuration>{inside}</q:Configuration>");
        ("AddConfiguration", inside)
    };
    camera
        .call(service, call, named + &inside, OPERATOR)
        .await?;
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
        let found = read(&answer, keys::MICROPHONE, Some("SourceToken"));
        let shown: Vec<(&str, &str)> = found
            .iter()
            .map(|part| (part.key.as_str(), part.name.as_str()))
            .collect();
        assert_eq!(shown, [("microphone:0", "Mic"), ("microphone:1", "1")]);
        assert_eq!(read(&answer, keys::METADATA, None).len(), 4);
    }
}
