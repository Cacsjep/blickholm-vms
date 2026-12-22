//! What a profile carries beside its video. Both media services tell it, in other words.

use bh_onvif::{Camera, Element, Failure, Service, USER, element};

/// The parts of one profile, named as in the newer service: `AudioSource`, `Metadata`, `PTZ`.
pub(crate) struct Carried {
    pub profile: String,
    pub parts: Vec<Element>,
}

impl Carried {
    pub fn has(&self, name: &str) -> bool {
        self.parts.iter().any(|part| part.name == name)
    }

    /// Whether it carries the sound of this microphone.
    pub fn hears(&self, microphone: &str) -> bool {
        let mut parts = self.parts.iter().filter(|part| part.name == "AudioSource");
        parts.any(|part| part.value("SourceToken") == Some(microphone))
    }

    pub fn has_metadata(&self, configuration: &str) -> bool {
        let mut parts = self.parts.iter().filter(|part| part.name == "Metadata");
        parts.any(|part| part.attribute("token") == Some(configuration))
    }
}

pub(crate) fn media(camera: &Camera) -> Service {
    if camera.uses_media1() {
        Service::Media1
    } else {
        Service::Media2
    }
}

pub(crate) async fn carried(camera: &Camera) -> Result<Vec<Carried>, Failure> {
    let service = media(camera);
    let inside = match service {
        Service::Media1 => String::new(),
        _ => element("q:Type", "All"),
    };
    let answer = camera.call(service, "GetProfiles", inside, USER).await?;
    Ok(read(&answer))
}

fn read(answer: &Element) -> Vec<Carried> {
    let profiles = answer.all("Profiles").filter_map(|profile| {
        // The older service has the parts directly in the profile.
        let inside = profile.all("Configurations").next().unwrap_or(profile);
        let parts = inside.children.iter().map(|part| {
            let mut part = part.clone();
            if let Some(name) = part.name.strip_suffix("Configuration") {
                part.name = name.to_owned();
            }
            part
        });
        Some(Carried {
            profile: profile.attribute("token")?.to_owned(),
            parts: parts.collect(),
        })
    });
    profiles.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_services_are_read_alike() {
        for answer in [
            "<r><Profiles token='p1'><Name>n</Name><Configurations><Metadata token='m'/>\
             <PTZ token='z'/></Configurations></Profiles></r>",
            "<r><Profiles token='p1'><Name>n</Name><MetadataConfiguration token='m'/>\
             <PTZConfiguration token='z'/></Profiles></r>",
        ] {
            let found = read(&Element::parse(answer.as_bytes()).unwrap());
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].profile, "p1");
            assert!(found[0].has("Metadata") && found[0].has("PTZ"));
            assert!(!found[0].has("AudioSource") && !found[0].hears("0"));
            assert!(found[0].has_metadata("m") && !found[0].has_metadata("z"));
        }
    }
}
