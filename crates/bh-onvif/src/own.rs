//! Makes the two stream profiles of our own. No call makes a new encoder, so each of them needs
//! one that is in no profile yet: changing any other would change a profile that is not ours.

use bh_driver::{Fault, WantedStream};
use bh_media::PictureSize;

use crate::camera::Camera;
use crate::encoder::{Part, area, choose, from_small, gop, options_of};
use crate::fault::Failure;
use crate::profile::{Encoder, Options, Profile, VideoSource};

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

impl Camera {
    /// A large and a small profile for one sensor, with a key frame each second. They are named
    /// `Blickholm <number> large` and `small`; those found by their name are used again as they
    /// are. An existing profile and its encoder are never changed. The error is only for a
    /// camera that could not be asked.
    pub async fn own_profiles(
        &self,
        source: &VideoSource,
        number: u32,
        large: &WantedStream,
        small: &WantedStream,
    ) -> Result<OwnProfiles, Failure> {
        let before = self.profiles().await?;
        let limit = self.encoder_limit(&source.configuration).await;
        let mut taken: Vec<String> = before
            .iter()
            .filter_map(|profile| Some(profile.encoder.as_ref()?.token.clone()))
            .collect();
        let mut plan = Plan {
            source,
            name: own_name(number, Part::Large),
            part: Part::Large,
            wanted: large,
            large: None,
        };
        let large = self.own_profile(&plan, &before, &mut taken).await?;
        if let Own::Made(profile) = &large {
            plan.large = profile.encoder.as_ref().and_then(|encoder| encoder.size);
        }
        plan.name = own_name(number, Part::Small);
        plan.part = Part::Small;
        plan.wanted = small;
        let small = if limit == Some(1) {
            let why = "the sensor runs only one encoder at a time".to_owned();
            existing(&plan, &before, why, String::new())
        } else {
            self.own_profile(&plan, &before, &mut taken).await?
        };
        Ok(OwnProfiles { large, small })
    }

    async fn own_profile(
        &self,
        plan: &Plan<'_>,
        before: &[Profile],
        taken: &mut Vec<String>,
    ) -> Result<Own, Failure> {
        let found = before.iter().find(|profile| profile.name == plan.name);
        if let Some(profile) = found.filter(|profile| profile.encoder.is_some()) {
            return Ok(Own::Made(profile.clone()));
        }
        match self.make(plan, found, taken).await {
            Ok(profile) => {
                taken.extend(
                    profile
                        .encoder
                        .as_ref()
                        .map(|encoder| encoder.token.clone()),
                );
                Ok(Own::Made(profile))
            }
            Err(failure) if failure.is_answer() || is_refusal(&failure) => {
                Ok(existing(plan, before, failure.reason(), failure.detail))
            }
            Err(failure) => Err(failure),
        }
    }

    /// `half` is one of ours that never got its encoder.
    async fn make(
        &self,
        plan: &Plan<'_>,
        half: Option<&Profile>,
        taken: &[String],
    ) -> Result<Profile, Failure> {
        let source = &plan.source.configuration;
        let token = match half {
            Some(profile) => profile.token.clone(),
            None => self.create_profile(&plan.name, source).await?,
        };
        match self.equip(plan, &token, taken).await {
            Ok(encoder) => Ok(Profile {
                token,
                name: plan.name.clone(),
                source: Some(plan.source.clone()),
                encoder: Some(encoder),
            }),
            Err(failure) => {
                // Only what this call made is removed.
                if half.is_none()
                    && let Err(left) = self.delete_profile(&token).await
                {
                    bh_log::warn!(
                        "{}: the unfinished profile {} could not be removed: {left}",
                        self.host(),
                        plan.name
                    );
                }
                Err(failure)
            }
        }
    }

    /// Finds a free encoder, sets it, puts it into the profile and reads back what it became.
    async fn equip(
        &self,
        plan: &Plan<'_>,
        profile: &str,
        taken: &[String],
    ) -> Result<Encoder, Failure> {
        self.add_source(profile, &plan.source.configuration).await?;
        let mut best: Option<(Encoder, Vec<Options>)> = None;
        let mut refused = None;
        let free = self.encoders(profile).await?;
        let free = free
            .iter()
            .filter(|encoder| !taken.contains(&encoder.token));
        for encoder in free.take(MAX_FREE) {
            let options = match self.encoder_options(&encoder.token, profile).await {
                Err(failure) if failure.is_answer() => {
                    refused = Some(failure);
                    continue;
                }
                options => options?,
            };
            let Some(chosen) = choose(&options, plan.wanted, plan.part, plan.large, encoder) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|(best, _)| is_better(plan.part, chosen.size, best.size))
            {
                best = Some((chosen, options));
            }
        }
        let Some((mut wanted, options)) = best else {
            return Err(refused.unwrap_or_else(|| {
                Failure::new(Fault::StreamEncodersFull {
                    running: None,
                    limit: None,
                })
            }));
        };
        self.set_encoder(&wanted).await?;
        self.add_encoder(profile, &wanted.token).await?;
        let made = self.encoder(&wanted.token).await?;
        // The distance of key frames counts pictures, so another rate needs another length.
        let length = options_of(&options, &made).and_then(|options| gop(made.rate, options));
        if made.rate.is_none() || length.is_none() || length == wanted.gop {
            return Ok(made);
        }
        wanted.rate = made.rate;
        wanted.gop = length;
        self.set_encoder(&wanted).await?;
        self.encoder(&wanted.token).await
    }
}

fn own_name(number: u32, part: Part) -> String {
    format!("Blickholm {number} {}", part.name())
}

/// The user may read, but not make a profile. The camera's own ones work all the same.
fn is_refusal(failure: &Failure) -> bool {
    matches!(
        failure.fault,
        Fault::AuthRightMissing { .. }
            | Fault::SettingRefused { .. }
            | Fault::StreamProfileMissing { .. }
            | Fault::DeviceBusy { .. }
    )
}

fn is_better(part: Part, one: Option<PictureSize>, other: Option<PictureSize>) -> bool {
    match (one, other, part) {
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
            (same && !profile.name.starts_with("Blickholm ")).then_some((profile, size))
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
