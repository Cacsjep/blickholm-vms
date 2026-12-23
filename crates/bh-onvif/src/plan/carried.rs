//! What a profile carries beside its video. Both media services tell it, in other words.

use crate::{Camera, Element, Failure, Service, USER, element};
use bh_driver::Fault;

/// The parts of one profile, named as in the newer service: `AudioSource`, `Metadata`, `PTZ`.
pub struct Carried {
    pub profile: String,
    pub name: String,
    pub parts: Vec<Element>,
}

impl Carried {
    pub fn has(&self, name: &str) -> bool {
        self.part(name).is_some()
    }

    pub fn part(&self, name: &str) -> Option<&Element> {
        self.parts.iter().find(|part| part.name == name)
    }

    /// The sensor it shows.
    pub fn sensor(&self) -> Option<&str> {
        self.part("VideoSource")?.value("SourceToken")
    }

    /// No profile is what was looked for: names it, and says what each one carries.
    pub fn none(wanted: String, all: &[Self]) -> Failure {
        let said = |one: &Self| {
            let parts: Vec<&str> = one.parts.iter().map(|part| part.name.as_str()).collect();
            format!("{} ({})", one.name, parts.join(" + "))
        };
        let mut offered: Vec<String> = all.iter().map(said).collect();
        if offered.is_empty() {
            offered.push("no profile at all".to_owned());
        }
        Failure::new(Fault::StreamProfileMissing {
            profile: wanted,
            offered,
        })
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

pub fn media(camera: &Camera) -> Service {
    if camera.uses_media1() {
        Service::Media1
    } else {
        Service::Media2
    }
}

pub async fn carried(camera: &Camera) -> Result<Vec<Carried>, Failure> {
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
            name: profile.value("Name").unwrap_or_default().to_owned(),
            parts: parts.collect(),
        })
    });
    profiles.collect()
}

/// An answer that is none, or a "no", counts as nothing there: the description says why.
pub fn lenient<T>(asked: Result<Vec<T>, Failure>) -> Result<Vec<T>, Failure> {
    match asked {
        Err(failure)
            if failure.is_answer() || matches!(failure.fault, Fault::AuthRightMissing { .. }) =>
        {
            Ok(Vec::new())
        }
        asked => asked,
    }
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
