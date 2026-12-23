//! What a sensor tells beside its pictures: events, and what the camera saw. By the specification
//! it comes from a media profile with a source and a metadata configuration, so each sensor gets
//! one of ours, `Blickholm <number> metadata`. A configuration that another profile has is never
//! changed. Without a free one the camera's own profile with metadata is opened as it is.

use bh_driver::Fault;
use bh_onvif::{Camera, Element, Failure, OPERATOR, Service, USER, VideoSource, element, escape};

use crate::carried::{Carried, carried, media};
use crate::choose::area;
use crate::own::{self, OURS, is_refusal};
use crate::parts::{self, ANALYTICS, METADATA};

/// Analytics and events, else one of them. What is refused each time stays as it is.
const WISHES: [(bool, bool); 3] = [(true, true), (false, true), (true, false)];

fn own_name(number: u32) -> String {
    format!("{OURS}{number} metadata")
}

/// Such a profile is none for video, also when the camera wanted an encoder in it.
pub(crate) fn is_ours(name: &str) -> bool {
    name.starts_with(OURS) && name.ends_with(" metadata")
}

pub(crate) async fn configurations(camera: &Camera) -> Result<Vec<Element>, Failure> {
    let ask = "GetMetadataConfigurations";
    let answer = camera.call(media(camera), ask, String::new(), USER).await?;
    Ok(answer.all("Configurations").cloned().collect())
}

/// The camera answered, but does not do it.
fn is_no(failure: &Failure) -> bool {
    failure.is_answer() || is_refusal(failure)
}

/// Makes the profile together with ours for video. What the camera refuses is told when somebody
/// wants the metadata.
pub(crate) async fn prepare(
    camera: &Camera,
    source: &VideoSource,
    number: u32,
) -> Result<(), Failure> {
    let making = async { make(camera, source, number, &carried(camera).await?).await };
    match making.await {
        Err(failure) if is_no(&failure) => {
            bh_log::info!("{}: no profile for metadata: {failure}", camera.host());
            Ok(())
        }
        made => made.map(|_| ()),
    }
}

/// Token and name of the profile to open for a sensor. Ours is made here when it is not there: the
/// camera may have been added before we made one, or somebody removed it.
pub(crate) async fn profile(
    camera: &Camera,
    sensor: &str,
    source: Option<(VideoSource, u32)>,
) -> Result<(String, String), Failure> {
    let all = carried(camera).await?;
    let mut wanted = "one with metadata".to_owned();
    let mut why = None;
    if let Some((source, number)) = source {
        wanted = own_name(number);
        match make(camera, &source, number, &all).await {
            Err(failure) if is_no(&failure) => why = Some(failure),
            made => return Ok((made?, wanted)),
        }
    }
    let mut theirs = all.iter().filter(|one| one.has(METADATA.name));
    if let Some(one) = theirs.find(|one| one.sensor().is_none_or(|shown| shown == sensor)) {
        return Ok((one.profile.clone(), one.name.clone()));
    }
    Err(match why {
        Some(failure) if matches!(failure.fault, Fault::AuthRightMissing { .. }) => failure,
        why => {
            let why = why.map(|failure| format!("{failure}\n{}", failure.detail));
            Carried::none(wanted, &all).with_detail(why.unwrap_or_default())
        }
    })
}

/// The token of ours, from before or made now.
async fn make(
    camera: &Camera,
    source: &VideoSource,
    number: u32,
    before: &[Carried],
) -> Result<String, Failure> {
    let name = own_name(number);
    let found = before.iter().find(|one| one.name == name);
    if let Some(found) = found.filter(|one| one.has(METADATA.name)) {
        return Ok(found.profile.clone());
    }
    // Before anything is made, so a camera without a free one is left alone.
    let all = configurations(camera).await?;
    if !all.iter().any(|one| is_free(one, "", before)) {
        return Err(none_free());
    }
    let token = match found {
        Some(found) => found.profile.clone(),
        None => camera.create_profile(&name, &source.configuration).await?,
    };
    match equip(camera, source, &token).await {
        Ok(()) => Ok(token),
        Err(failure) => {
            if found.is_none() {
                own::take_away(camera, &token, &name).await;
            }
            Err(failure)
        }
    }
}

async fn equip(camera: &Camera, source: &VideoSource, profile: &str) -> Result<(), Failure> {
    camera.add_source(profile, &source.configuration).await?;
    // Read now: a camera may put a configuration into a new profile by itself.
    let now = carried(camera).await?;
    let ours = now.iter().find(|one| one.profile == profile);
    let has = |name: &str| ours.is_some_and(|ours| ours.has(name));
    if !has(METADATA.name) {
        let fitting = parts::fitting(camera, profile, &METADATA).await?;
        let mut free = fitting.iter().filter(|one| is_free(one, profile, &now));
        let free = free.next().ok_or_else(none_free)?;
        switch_on(camera, free).await?;
        let token = free.attribute("token").unwrap_or_default();
        parts::put(camera, profile, &METADATA, token).await?;
    }
    // Without it the metadata has the events only.
    if !has(ANALYTICS.name) {
        parts::add(camera, profile, &ANALYTICS).await?;
    }
    Ok(())
}

fn none_free() -> Failure {
    Failure::new(Fault::Unexpected {
        asked: "GetMetadataConfigurations".to_owned(),
        answer: "each metadata configuration belongs to a profile already".to_owned(),
    })
}

/// Whether no other profile has it, and the camera counts no user we do not know.
fn is_free(configuration: &Element, own: &str, profiles: &[Carried]) -> bool {
    let Some(token) = configuration.attribute("token") else {
        return false;
    };
    let count = configuration.value("UseCount").unwrap_or("0");
    let mut users = profiles.iter().filter(|one| one.has_metadata(token));
    match users.next() {
        None => count == "0",
        Some(user) => user.profile == own && users.next().is_none() && matches!(count, "0" | "1"),
    }
}

async fn switch_on(camera: &Camera, now: &Element) -> Result<(), Failure> {
    let service = media(camera);
    for (analytics, events) in WISHES {
        let mut inside = written(now, analytics, events);
        if service == Service::Media1 {
            inside += &element("q:ForcePersistence", true);
        }
        let call = "SetMetadataConfiguration";
        match camera.call(service, call, inside, OPERATOR).await {
            Err(failure) if is_no(&failure) => bh_log::info!(
                "{}: metadata with analytics {analytics} and events {events}: {failure}",
                camera.host()
            ),
            done => return done.map(|_| ()),
        }
    }
    Ok(())
}

/// In the order of the schema. Events without a filter are all events.
fn written(now: &Element, analytics: bool, events: bool) -> String {
    let as_is = |name: &str| now.all(name).map(again).collect::<String>();
    format!(
        "<q:Configuration token=\"{}\">{}{}{}{}{}{}{}</q:Configuration>",
        escape(now.attribute("token").unwrap_or_default()),
        as_is("Name"),
        as_is("UseCount"),
        as_is("PTZStatus"),
        if events { "<tt:Events/>" } else { "" },
        element("tt:Analytics", analytics),
        as_is("Multicast"),
        as_is("SessionTimeout"),
    )
}

/// Only for parts whose elements are all of ONVIF's shared types.
fn again(part: &Element) -> String {
    let inside = if part.children.is_empty() {
        escape(part.text.as_deref().unwrap_or_default())
    } else {
        part.children.iter().map(again).collect()
    };
    format!("<tt:{0}>{inside}</tt:{0}>", part.name)
}

/// A camera may refuse a stream without an encoder ("IncompleteConfiguration"). Then the smallest
/// free one goes in, as it is; its video is never set up. `false`: there is none, or it has one.
pub(crate) async fn add_video(camera: &Camera, profile: &str) -> Result<bool, Failure> {
    let profiles = camera.profiles().await?;
    let mut all = profiles.iter();
    if all.any(|one| one.token == profile && (one.encoder.is_some() || !is_ours(&one.name))) {
        return Ok(false);
    }
    let encoders = camera.encoders(profile).await?;
    let free = encoders.iter();
    let free = free.filter(|one| own::is_free(one, profile, &profiles));
    let Some(small) = free.min_by_key(|one| one.size.map_or(u64::MAX, area)) else {
        return Ok(false);
    };
    camera.add_encoder(profile, &small.token).await?;
    Ok(true)
}
