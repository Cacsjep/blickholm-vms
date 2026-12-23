//! Makes the two stream profiles of our own. No call makes a new encoder, so each of them needs
//! one that is in no profile yet: changing any other would change a profile that is not ours.

use crate::{Camera, Encoder, Failure, Options, Profile, VideoSource};
use bh_driver::{Fault, StreamRole, WantedStream};
use bh_media::{Codec, PictureSize};

use crate::plan::choose::{Part, area, choose, from_small, gop};
use crate::plan::streams::options_of;

/// How the names of our own profiles begin.
pub const OURS: &str = "Blickholm ";
/// Of the free encoders, so many are asked what they can.
const MAX_FREE: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct OwnProfiles {
    pub large: Own,
    pub small: Own,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Own {
    /// Ours, made now or found from before.
    Made(Profile),
    /// One the camera had before; `None` when it has none with video. The fault is
    /// `StreamProfileNotCreated`.
    Existing {
        profile: Option<Profile>,
        why: Failure,
    },
}

/// What is needed for one of the two.
struct Plan<'a> {
    source: &'a VideoSource,
    name: String,
    part: Part,
    wanted: &'a WantedStream,
    /// The size of the large stream, once it is known.
    large: Option<PictureSize>,
}

/// A large and a small profile for one sensor, with a key frame each second. They are named
/// `Blickholm <number> large` and `small`; those found by their name are used again. An
/// existing profile and its encoder are never changed. The error is only for a
/// camera that could not be asked.
pub async fn own_profiles(
    camera: &Camera,
    source: &VideoSource,
    number: u32,
    large: &WantedStream,
    small: &WantedStream,
) -> Result<OwnProfiles, Failure> {
    let before = camera.profiles().await?;
    let mut plan = Plan {
        source,
        name: own_name(number, Part::Large),
        part: Part::Large,
        wanted: large,
        large: None,
    };
    let large = own_profile(camera, &plan, &before).await?;
    if let Own::Made(profile) = &large {
        plan.large = profile.encoder.as_ref().and_then(|encoder| encoder.size);
    }
    plan.name = own_name(number, Part::Small);
    plan.part = Part::Small;
    plan.wanted = small;
    // How many encoders the camera guarantees to run at once is not asked: it is the least
    // it promises for any settings, and most run more.
    let small = own_profile(camera, &plan, &before).await?;
    Ok(OwnProfiles { large, small })
}

async fn own_profile(camera: &Camera, plan: &Plan<'_>, before: &[Profile]) -> Result<Own, Failure> {
    let found = before.iter().find(|profile| profile.name == plan.name);
    if let Some((profile, encoder)) = found.and_then(|one| Some((one, one.encoder.as_ref()?))) {
        let encoder = refit(camera, plan, encoder, &profile.token, before).await?;
        return Ok(Own::Made(Profile {
            encoder: Some(encoder),
            ..profile.clone()
        }));
    }
    match make(camera, plan, found).await {
        Ok(profile) => Ok(Own::Made(profile)),
        Err(failure) if failure.is_answer() || is_refusal(&failure) => {
            Ok(existing(plan, before, failure.reason(), failure.detail))
        }
        Err(failure) => Err(failure),
    }
}

/// The encoder of a profile of ours from before, with another codec or distance of key frames
/// where they are not what is wanted now. It stays as it is when somebody else uses it too, or
/// the camera refuses.
async fn refit(
    camera: &Camera,
    plan: &Plan<'_>,
    now: &Encoder,
    profile: &str,
    before: &[Profile],
) -> Result<Encoder, Failure> {
    let refitting = async {
        let options = camera.encoder_options(&now.token, profile).await?;
        let wanted = choose(&options, plan.wanted, plan.part, plan.large, now)
            .filter(|wanted| (wanted.codec, wanted.gop) != (now.codec, now.gop));
        match wanted.filter(|_| is_free(now, profile, before)) {
            Some(wanted) => apply(camera, wanted, &options, None).await,
            None => Ok(now.clone()),
        }
    };
    match refitting.await {
        Err(failure) if failure.is_answer() || is_refusal(&failure) => Ok(now.clone()),
        encoder => encoder,
    }
}

/// `half` is one of ours that never got its encoder.
async fn make(
    camera: &Camera,
    plan: &Plan<'_>,
    half: Option<&Profile>,
) -> Result<Profile, Failure> {
    let source = &plan.source.configuration;
    let token = match half {
        Some(profile) => profile.token.clone(),
        None => camera.create_profile(&plan.name, source).await?,
    };
    match equip(camera, plan, &token).await {
        Ok(encoder) => Ok(Profile {
            token,
            name: plan.name.clone(),
            source: Some(plan.source.clone()),
            encoder: Some(encoder),
        }),
        Err(failure) => {
            // Only what this call made is removed.
            if half.is_none() {
                take_away(camera, &token, &plan.name).await;
            }
            Err(failure)
        }
    }
}

/// One that was begun and could not be finished.
pub async fn take_away(camera: &Camera, token: &str, name: &str) {
    if let Err(left) = camera.delete_profile(token).await {
        bh_log::warn!(
            "{}: the unfinished profile {name} could not be removed: {left}",
            camera.host()
        );
    }
}

/// Finds a free encoder and gives it to the profile.
async fn equip(camera: &Camera, plan: &Plan<'_>, profile: &str) -> Result<Encoder, Failure> {
    camera
        .add_source(profile, &plan.source.configuration)
        .await?;
    let mut best: Option<(Encoder, Vec<Options>)> = None;
    let mut refused = None;
    // Read now: a camera may put an encoder into a new profile by itself.
    let profiles = camera.profiles().await?;
    let encoders = camera.encoders(profile).await?;
    let free = encoders
        .iter()
        .filter(|one| is_free(one, profile, &profiles));
    for encoder in free.take(MAX_FREE) {
        refused = Some(Failure::new(Fault::Unexpected {
            asked: "GetVideoEncoderConfigurationOptions".to_owned(),
            answer: "no free encoder configuration can send the wanted codec".to_owned(),
        }));
        let options = match camera.encoder_options(&encoder.token, profile).await {
            Err(failure) if failure.is_answer() => {
                refused = Some(failure);
                continue;
            }
            options => options?,
        };
        let Some(chosen) = choose(&options, plan.wanted, plan.part, plan.large, encoder) else {
            continue;
        };
        // Many cameras have a row of equal ones; the first two tell it.
        if chosen.codec == Some(Codec::H264)
            && best.as_ref().is_some_and(|(_, known)| *known == options)
        {
            break;
        }
        if best
            .as_ref()
            .is_none_or(|(best, _)| is_better(plan.part, &chosen, best))
        {
            best = Some((chosen, options));
        }
    }
    let Some((wanted, options)) = best else {
        return Err(refused.unwrap_or_else(|| {
            Failure::new(Fault::StreamEncodersFull {
                running: None,
                limit: None,
            })
        }));
    };
    apply(camera, wanted, &options, Some(profile)).await
}

/// Sets an encoder, puts it into a profile and reads back what it became.
async fn apply(
    camera: &Camera,
    mut wanted: Encoder,
    options: &[Options],
    into: Option<&str>,
) -> Result<Encoder, Failure> {
    camera.set_encoder(&wanted).await?;
    if let Some(profile) = into {
        camera.add_encoder(profile, &wanted.token).await?;
    }
    let made = camera.encoder(&wanted.token).await?;
    // The distance of key frames counts pictures, so another rate needs another length.
    let length = options_of(&made, options).and_then(|options| gop(made.rate, options));
    if made.rate.is_none() || length.is_none() || length == wanted.gop {
        return Ok(made);
    }
    wanted.rate = made.rate;
    wanted.gop = length;
    camera.set_encoder(&wanted).await?;
    camera.encoder(&wanted.token).await
}

fn own_name(number: u32, part: Part) -> String {
    format!("{OURS}{number} {}", part.name())
}

/// Which of our two profiles has this name. `None`: neither. The camera keeps nothing else of ours
/// by which we could know it again.
pub fn role(name: &str) -> Option<StreamRole> {
    let (number, part) = name.trim().strip_prefix(OURS)?.split_once(' ')?;
    number.parse::<u32>().ok()?;
    if part == Part::Large.name() {
        Some(StreamRole::Large)
    } else if part == Part::Small.name() {
        Some(StreamRole::Small)
    } else {
        None
    }
}

/// The user may read, but not make a profile. The camera's own ones work all the same.
pub fn is_refusal(failure: &Failure) -> bool {
    matches!(
        failure.fault,
        Fault::AuthRightMissing { .. }
            | Fault::SettingRefused { .. }
            | Fault::StreamProfileMissing { .. }
            | Fault::DeviceBusy { .. }
    )
}

/// Whether setting it changes nobody else's stream: no other profile has it, and the camera counts
/// no user we do not know.
pub fn is_free(encoder: &Encoder, own: &str, profiles: &[Profile]) -> bool {
    let mut users = profiles.iter().filter(|profile| {
        let used = profile.encoder.as_ref();
        used.is_some_and(|used| used.token == encoder.token)
    });
    match users.next() {
        None => encoder.rest.use_count == 0,
        Some(user) => user.token == own && users.next().is_none() && encoder.rest.use_count <= 1,
    }
}

/// H.264 comes before size, because every browser plays it.
fn is_better(part: Part, one: &Encoder, other: &Encoder) -> bool {
    let is_h264 = |encoder: &Encoder| encoder.codec == Some(Codec::H264);
    if is_h264(one) != is_h264(other) {
        return is_h264(one);
    }
    match (one.size, other.size, part) {
        (Some(one), Some(other), Part::Large) => area(one) > area(other),
        (Some(one), Some(other), Part::Small) => from_small(one) < from_small(other),
        (one, other, _) => one.is_some() && other.is_none(),
    }
}

/// The camera's own profiles instead: the largest, and the one nearest to a small stream. A
/// single one serves as both.
fn existing(plan: &Plan<'_>, before: &[Profile], reason: String, detail: String) -> Own {
    let usable: Vec<(&Profile, PictureSize)> = before
        .iter()
        .filter_map(|profile| {
            let same = profile.source.as_ref()?.sensor == plan.source.sensor;
            let size = profile.encoder.as_ref()?.size?;
            (same && !profile.name.starts_with(OURS)).then_some((profile, size))
        })
        .collect();
    let all = || usable.iter().copied();
    let large = all().max_by_key(|(_, size)| area(*size));
    let small = all().min_by_key(|(_, size)| from_small(*size));
    let name = |found: Option<(&Profile, PictureSize)>| {
        found.map_or_else(|| "none".to_owned(), |(profile, _)| profile.name.clone())
    };
    let why = Failure::new(Fault::StreamProfileNotCreated {
        reason: Some(reason),
        large: name(large),
        small: name(small),
    })
    .with_detail(detail);
    let profile = match plan.part {
        Part::Large => large,
        Part::Small => small,
    };
    Own::Existing {
        profile: profile.map(|(profile, _)| profile.clone()),
        why,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_role_is_that_of_the_name_we_gave() {
        assert_eq!(role(&own_name(1, Part::Large)), Some(StreamRole::Large));
        assert_eq!(role(&own_name(12, Part::Small)), Some(StreamRole::Small));
        for name in [
            "Blickholm 1 metadata",
            "Blickholm large",
            "Blickholm yard large",
            "Main large",
            "",
        ] {
            assert_eq!(role(name), None, "{name}");
        }
    }
}
