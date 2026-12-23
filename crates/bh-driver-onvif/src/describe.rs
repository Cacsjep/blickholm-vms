//! What the camera is and has, asked one after the other.

use bh_driver::{
    Call, Description, DriverError, Fault, Function, Missing, Part, Sensor, Step, StepState,
    StreamFacts,
};
use bh_media::Codec;
use bh_onvif::{Camera, Failure, Profile, Service, USER};

use crate::device::{Layout, OnvifDevice};
use crate::errors::{error, optional};
use crate::own::OURS;
use crate::{keys, metadata, parts, ptz, relays, sound};

pub(crate) async fn describe(
    device: &OnvifDevice,
    call: Call<'_>,
) -> Result<Description, DriverError> {
    let camera = &device.camera;
    let failed = |failure| error(failure, Step::ReadDevice, call.at);
    call.report.step(Step::ReadDevice, StepState::Running);
    let mut missing = Vec::new();
    let mut description = has(camera, &mut missing).await.map_err(failed)?;
    let told = metadata::configurations(camera).await;
    let told = optional(told, Function::Metadata, &mut missing).map_err(failed)?;
    let relays = relays::relays(camera).await;
    let relays = optional(relays, Function::Outputs, &mut missing).map_err(failed)?;
    description.outputs = relays
        .iter()
        .filter_map(|relay| keys::part(keys::OUTPUT, &relay.token, None))
        .collect();
    let heads = optional(ptz::heads(camera).await, Function::Ptz, &mut missing);
    let heads = heads.map_err(failed)?;
    if !camera.has(Service::Events) {
        missing.push(Missing {
            function: Function::Events,
            why: Fault::FunctionMissing {
                function: Function::Events,
            },
        });
    }
    let found = vec![
        ("firmware", shown(description.firmware.as_ref())),
        ("inputs", description.inputs.len().to_string()),
        ("outputs", description.outputs.len().to_string()),
    ];
    call.report.step(Step::ReadDevice, StepState::Done(found));

    call.report.step(Step::ReadStreams, StepState::Running);
    let profiles = camera.profiles().await;
    let profiles = profiles.map_err(|failure| error(failure, Step::ReadStreams, call.at))?;
    let layout = Layout {
        profiles,
        heads,
        relays,
    };
    description.sensors = sensors(&layout);
    if !told.is_empty() {
        description.metadata = description.sensors.iter().filter_map(tells).collect();
    }
    description.missing = missing;
    device.learn(|known| *known = layout);
    let found = vec![("streams", list(&description.sensors))];
    call.report.step(Step::ReadStreams, StepState::Done(found));
    Ok(description)
}

/// The metadata of a sensor, whichever of the camera's configurations it comes from.
fn tells(sensor: &Sensor) -> Option<Part> {
    let token = sensor.key.strip_prefix(keys::SENSOR)?;
    let part = keys::part(keys::METADATA, token, Some("Metadata"))?;
    Some(Part {
        sensor: Some(sensor.key.clone()),
        codec: Some(Codec::OnvifMetadata),
        ..part
    })
}

/// Everything but the sensors, their metadata and what moves or switches.
async fn has(camera: &Camera, missing: &mut Vec<Missing>) -> Result<Description, Failure> {
    let information = camera.information();
    let sound = optional(sound::microphones(camera).await, Function::Sound, missing)?;
    // Without speakers or inputs nothing is missing that the contract has a name for.
    let unnamed = &mut Vec::new();
    let speakers = optional(parts::speakers(camera).await, Function::Talk, unnamed)?;
    let inputs = optional(relays::inputs(camera).await, Function::Events, unnamed)?;
    Ok(Description {
        maker: information.manufacturer,
        model: information.model,
        firmware: information.firmware,
        serial: information.serial,
        mac: mac(camera).await?,
        microphones: sound,
        speakers,
        inputs,
        ..Description::default()
    })
}

/// Of the first network interface that is on. Many users may not read it.
async fn mac(camera: &Camera) -> Result<Option<String>, Failure> {
    let asked = camera.call(Service::Device, "GetNetworkInterfaces", String::new(), USER);
    let answer = match asked.await {
        Err(failure)
            if failure.is_answer() || matches!(failure.fault, Fault::AuthRightMissing { .. }) =>
        {
            return Ok(None);
        }
        answer => answer?,
    };
    let mut on = answer
        .all("NetworkInterfaces")
        .filter(|one| one.value("Enabled") != Some("false"));
    Ok(on.find_map(|one| {
        let info = one.all("Info").next()?;
        info.value("HwAddress").map(str::to_owned)
    }))
}

/// One for each sensor, with its streams: ours first, so that of two equal ones the model's
/// automatic choice takes the one with a key frame each second. The names of ours end in
/// `large` and `small`.
pub(crate) fn sensors(layout: &Layout) -> Vec<Sensor> {
    let usable = |sensor: &&str| keys::is_usable(&keys::key(keys::SENSOR, sensor));
    let tokens = layout.sensors().into_iter().filter(usable);
    let mut sensors: Vec<Sensor> = tokens
        .enumerate()
        .map(|(place, token)| Sensor {
            key: keys::key(keys::SENSOR, token),
            name: (place + 1).to_string(),
            streams: streams(layout, |profile| {
                profile
                    .source
                    .as_ref()
                    .is_some_and(|source| source.sensor == token)
            }),
            ptz: layout.head(token).is_some(),
        })
        .collect();
    // A camera that names no sensor for its video has one all the same.
    let unnamed = streams(layout, |profile| profile.source.is_none());
    match sensors.first_mut() {
        Some(first) => first.streams.extend(unnamed),
        None if !unnamed.is_empty() => sensors.push(Sensor {
            key: keys::key(keys::SENSOR, "1"),
            name: "1".to_owned(),
            streams: unnamed,
            ptz: false,
        }),
        None => {}
    }
    sensors
}

fn streams(layout: &Layout, belongs: impl Fn(&Profile) -> bool) -> Vec<StreamFacts> {
    let all = layout.profiles.iter().filter(|profile| belongs(profile));
    let mut streams: Vec<StreamFacts> = all.filter_map(facts).collect();
    streams.sort_by_key(|stream| !stream.name.starts_with(OURS));
    streams
}

/// `None` for a profile without video.
fn facts(profile: &Profile) -> Option<StreamFacts> {
    let encoder = profile.encoder.as_ref()?;
    if metadata::is_ours(&profile.name) {
        return None;
    }
    let dynamic = encoder.dynamic_gop == Some(true);
    let name = match profile.name.trim() {
        "" => profile.token.as_str(),
        name => name,
    };
    keys::is_usable(&profile.token).then(|| StreamFacts {
        key: profile.token.clone(),
        name: name.to_owned(),
        codec: encoder.codec,
        size: encoder.size,
        rate: encoder.rate,
        // A camera that stretches the distance by itself has no fixed one, only a longest.
        gop: if dynamic {
            encoder.max_gop
        } else {
            encoder.gop
        },
    })
}

fn shown(text: Option<&String>) -> String {
    text.map_or_else(|| "not known".to_owned(), Clone::clone)
}

/// `Large 3840 x 2160 H.265, Small 640 x 360 H.264`
fn list(sensors: &[Sensor]) -> String {
    let one = |stream: &StreamFacts| {
        let size = stream.size.map(|size| format!(" {size}"));
        let codec = stream.codec.map(|codec| format!(" {codec}"));
        let (size, codec) = (size.unwrap_or_default(), codec.unwrap_or_default());
        format!("{}{size}{codec}", stream.name)
    };
    let streams = sensors.iter().flat_map(|sensor| &sensor.streams);
    streams.map(one).collect::<Vec<_>>().join(", ")
}
