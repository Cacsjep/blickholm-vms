//! Reads and changes settings, one at a time and each read back, and makes our own profiles.

use bh_driver::{
    Answer, Call, Changed, DriverError, Fault, ProfileMade, ProfilesMade, Setting, SettingValue,
    Settings, Step, StepState, WantedProfiles,
};
use bh_onvif::{Encoder, Failure, Options, Profile, VideoSource};

use crate::device::OnvifDevice;
use crate::errors::{error, within};
use crate::image::{self, Image};
use crate::own::{OURS, Own, is_free, own_profiles};
use crate::{keys, metadata, parts, streams};
use bh_driver::values::{check, is_same, shown};

const SHARED: &str = "this stream shares its encoder configuration with another profile, which \
                      would change too";

/// What the settings of a part are made of.
enum Source {
    /// The device itself, or a part without settings.
    Nothing,
    Stream(Box<Encoder>, Vec<Options>),
    Image(String, Image),
}

impl Source {
    fn settings(&self) -> Vec<Setting> {
        match self {
            Self::Nothing => Vec::new(),
            Self::Stream(encoder, options) => streams::settings(encoder, options),
            Self::Image(_, image) => image.settings(),
        }
    }
}

impl OnvifDevice {
    async fn source(&self, part: Option<&str>) -> Result<Source, Failure> {
        let Some(part) = part else {
            return Ok(Source::Nothing);
        };
        if let Some(sensor) = part.strip_prefix(keys::SENSOR) {
            let image = image::read(&self.camera, sensor).await?;
            return Ok(image.map_or(Source::Nothing, |image| {
                Source::Image(sensor.to_owned(), image)
            }));
        }
        let layout = self.layout();
        let Some(encoder) = layout.profile(part).and_then(|one| one.encoder.as_ref()) else {
            return Ok(Source::Nothing);
        };
        let encoder = self.camera.encoder(&encoder.token).await?;
        let options = self.camera.encoder_options(&encoder.token, part).await?;
        Ok(Source::Stream(Box::new(encoder), options))
    }

    /// The same for a change. Who has which encoder is read anew first: a profile may have got
    /// another one since.
    async fn fresh(&self, part: Option<&str>) -> Result<Source, Failure> {
        if part.is_some_and(|part| !part.starts_with(keys::SENSOR)) {
            let profiles = self.camera.profiles().await?;
            self.learn(|layout| layout.profiles = profiles);
        }
        self.source(part).await
    }

    /// Whether anybody else uses the encoder of a stream of ours, also the other one of ours.
    /// Then a value set here would change that one behind the back of whoever made it.
    fn is_shared(&self, part: Option<&str>, source: &Source) -> bool {
        let (Source::Stream(encoder, _), Some(part)) = (source, part) else {
            return false;
        };
        let layout = self.layout();
        let is_ours = |profile: &Profile| profile.name.starts_with(OURS);
        layout.profile(part).is_some_and(is_ours) && !is_free(encoder, part, &layout.profiles)
    }

    /// `source` is how things stand before, and after it how they stand then.
    async fn change_one(
        &self,
        call: Call<'_>,
        part: Option<&str>,
        source: &mut Source,
        (key, value): &(String, SettingValue),
    ) -> Changed {
        let failed = |fault| Changed::Failed(DriverError::new(fault, Step::InUse, call.at));
        let unknown = || Fault::SettingRefused {
            setting: key.clone(),
            value: shown(value),
            reason: Some("this part of the device has no such setting".to_owned()),
        };
        let find = |source: &Source| source.settings().into_iter().find(|one| one.key == *key);
        let Some(now) = find(source) else {
            return failed(unknown());
        };
        if let Err(fault) = check(&now, value) {
            return failed(fault);
        }
        if is_same(&now.value, value) {
            return Changed::Done { restarts: false };
        }
        let restarts = now.restarts;
        let sent = match source {
            Source::Nothing => None,
            Source::Stream(encoder, options) => {
                match streams::changed(encoder, options, key, value) {
                    Some(wanted) => Some(self.camera.set_encoder(&wanted).await),
                    None => None,
                }
            }
            Source::Image(sensor, image) => match image.change(key, value) {
                Some(inside) => Some(image::write(&self.camera, sensor, &inside).await),
                None => None,
            },
        };
        let read = match sent {
            None => return failed(unknown()),
            Some(Ok(())) => self.source(part).await,
            Some(Err(failure)) => Err(refused(failure, key, value)),
        };
        match read {
            Ok(read) => *source = read,
            Err(failure) => return Changed::Failed(error(failure, Step::InUse, call.at)),
        }
        match find(source) {
            Some(got) if !is_same(&got.value, value) => Changed::DoneOther {
                asked: value.clone(),
                got: got.value,
                restarts,
            },
            _ => Changed::Done { restarts },
        }
    }

    async fn make_profiles(
        &self,
        call: Call<'_>,
        wanted: &WantedProfiles,
    ) -> Result<ProfilesMade, DriverError> {
        call.report.step(Step::SetUp, StepState::Running);
        let failed = |failure| error(failure, Step::SetUp, call.at);
        let Some((source, number)) = self.sensor(&wanted.sensor) else {
            let fault = Fault::StreamProfileMissing {
                profile: wanted.sensor.clone(),
                offered: Vec::new(),
            };
            return Err(DriverError::new(fault, Step::SetUp, call.at));
        };
        let camera = &self.camera;
        let made = own_profiles(camera, &source, number, &wanted.large, &wanted.small);
        let made = made.await.map_err(failed)?;
        let ours: Vec<&str> = [&made.large, &made.small]
            .into_iter()
            .filter_map(|one| match one {
                Own::Made(profile) => Some(profile.token.as_str()),
                Own::Existing { .. } => None,
            })
            .collect();
        if !ours.is_empty() {
            parts::complete(camera, &ours).await.map_err(failed)?;
        }
        let own_metadata = metadata::prepare(camera, &source, number);
        own_metadata.await.map_err(failed)?;
        let profiles = camera.profiles().await.map_err(failed)?;
        self.learn(|layout| layout.profiles = profiles);
        let made = ProfilesMade {
            large: outcome(made.large, call)?,
            small: outcome(made.small, call)?,
        };
        let state = match [&made.large, &made.small].map(why) {
            [Some(why), _] | [None, Some(why)] => StepState::Notice(why.clone()),
            [None, None] => StepState::Done(vec![("profiles", "2".to_owned())]),
        };
        call.report.step(Step::SetUp, state);
        Ok(made)
    }

    /// The source of a sensor and its number, which stands in the names of our profiles.
    pub(crate) fn sensor(&self, key: &str) -> Option<(VideoSource, u32)> {
        let token = key.strip_prefix(keys::SENSOR)?;
        let layout = self.layout();
        let place = layout.sensors().iter().position(|one| *one == token)?;
        let mut sources = layout.profiles.into_iter().filter_map(|one| one.source);
        let source = sources.find(|source| source.sensor == token)?;
        Some((source, u32::try_from(place).ok()?.checked_add(1)?))
    }
}

fn why(made: &ProfileMade) -> Option<&DriverError> {
    match made {
        ProfileMade::Created { .. } => None,
        ProfileMade::Existing { why, .. } => Some(why),
    }
}

fn outcome(own: Own, call: Call<'_>) -> Result<ProfileMade, DriverError> {
    match own {
        Own::Made(profile) => Ok(ProfileMade::Created {
            stream: profile.token,
        }),
        Own::Existing { profile, why } => {
            let why = error(why, Step::SetUp, call.at);
            match profile {
                Some(profile) => Ok(ProfileMade::Existing {
                    stream: profile.token,
                    why,
                }),
                // Neither ours nor one from before: there is no video at all.
                None => Err(why),
            }
        }
    }
}

/// What the camera said, with our name for the setting.
fn refused(mut failure: Failure, key: &str, value: &SettingValue) -> Failure {
    let reason = match &failure.fault {
        Fault::SettingRefused { reason, .. } | Fault::DeviceFault { reason } => reason.clone(),
        Fault::Unexpected { answer, .. } => Some(answer.clone()),
        _ => return failure,
    };
    failure.fault = Fault::SettingRefused {
        setting: key.to_owned(),
        value: shown(value),
        reason,
    };
    failure
}

impl Settings for OnvifDevice {
    fn read<'a>(&'a self, call: Call<'a>, part: Option<&'a str>) -> Answer<'a, Vec<Setting>> {
        let work = async move {
            let source = self.source(part).await;
            let source = source.map_err(|failure| error(failure, Step::InUse, call.at))?;
            Ok(source.settings())
        };
        Box::pin(within(call, "its settings", Step::InUse, work))
    }

    fn change<'a>(
        &'a self,
        call: Call<'a>,
        part: Option<&'a str>,
        changes: &'a [(String, SettingValue)],
    ) -> Answer<'a, Vec<Changed>> {
        let work = async move {
            let source = self.fresh(part).await;
            let mut source = source.map_err(|failure| error(failure, Step::InUse, call.at))?;
            let is_shared = self.is_shared(part, &source);
            // What fits the other values depends on the codec, so that one goes first.
            let mut order: Vec<_> = changes.iter().enumerate().collect();
            order.sort_by_key(|(_, (key, _))| key != streams::CODEC);
            let mut changed = Vec::new();
            for (place, change) in order {
                if is_shared {
                    let fault = Fault::SettingRefused {
                        setting: change.0.clone(),
                        value: shown(&change.1),
                        reason: Some(SHARED.to_owned()),
                    };
                    let error = DriverError::new(fault, Step::InUse, call.at);
                    changed.push((place, Changed::Failed(error)));
                    continue;
                }
                let done = self.change_one(call, part, &mut source, change).await;
                changed.push((place, done));
            }
            changed.sort_by_key(|(place, _)| *place);
            Ok(changed.into_iter().map(|(_, changed)| changed).collect())
        };
        Box::pin(within(call, "to change its settings", Step::InUse, work))
    }

    fn create_profiles<'a>(
        &'a self,
        call: Call<'a>,
        wanted: &'a WantedProfiles,
    ) -> Answer<'a, ProfilesMade> {
        let work = self.make_profiles(call, wanted);
        Box::pin(within(call, "to make stream profiles", Step::SetUp, work))
    }
}
