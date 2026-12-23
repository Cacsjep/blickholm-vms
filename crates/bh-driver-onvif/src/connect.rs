//! Whether an ONVIF camera answers, and signing in to it.

use std::sync::Arc;

use bh_driver::{
    Call, Certainty, Connected, DriverError, Fault, Known, Login, Probe, SignIn, Step, StepState,
    Target, Warning, Way,
};
use bh_onvif::{Camera, Failure, Profile};

use crate::device::OnvifDevice;
use crate::errors::{error, is_sign_in, step_of, within};
use crate::metadata;

/// Key frames further apart than this are worth a warning.
const FAR_SECONDS: f32 = 4.0;
const OPEN_VIDEO: &str = "a stream is encrypted only when its transport is set so";

fn target(call: Call<'_>, target: &Target, known: &Known) -> bh_onvif::Target {
    bh_onvif::Target {
        host: call.at.address.clone(),
        port: target.port,
        login: target.login.clone(),
        certificate: known.certificate.clone(),
        encrypted: known.way.is_some_and(|way| way.encrypted),
        before: known.way.map(|way| way.sign_in),
    }
}

/// The step follows from what failed.
fn failed(failure: Failure, call: Call<'_>) -> DriverError {
    let step = step_of(&failure.fault);
    error(failure, step, call.at)
}

pub(crate) async fn probe(call: Call<'_>, asked: &Target) -> Result<Probe, DriverError> {
    call.report.step(Step::Identify, StepState::Running);
    let target = target(call, asked, &Known::default());
    let looking = async {
        let camera = Camera::connect(&target).await;
        camera.map_err(|failure| failed(failure, call))
    };
    let probe = match within(call, "GetDeviceInformation", Step::Identify, looking).await {
        Ok(camera) => {
            let information = camera.information();
            Probe::Yes {
                certainty: Certainty::Likely,
                why: format!(
                    "it answers in ONVIF as {} {}",
                    information.manufacturer.unwrap_or_default(),
                    information.model.unwrap_or_default()
                ),
            }
        }
        Err(error) => judge(error)?,
    };
    if let Probe::Yes { .. } = probe {
        let found = vec![("protocol", "ONVIF".to_owned())];
        call.report.step(Step::Identify, StepState::Done(found));
    }
    Ok(probe)
}

/// What a failed look says about the device. An error stays one when nothing is known of what
/// is there.
fn judge(error: DriverError) -> Result<Probe, DriverError> {
    let why = error.api_error().error;
    match error.fault() {
        // Only an ONVIF device asks for a login in this way.
        fault if is_sign_in(fault) => Ok(Probe::Yes {
            certainty: Certainty::Likely,
            why,
        }),
        Fault::NetPortClosed { .. } | Fault::ProtocolOther { .. } | Fault::ProtocolOff { .. } => {
            Ok(Probe::No { why })
        }
        Fault::NetUnreachable
        | Fault::NetNameUnknown { .. }
        | Fault::NetLost { .. }
        | Fault::TimeoutConnect { .. }
        | Fault::TimeoutTls { .. }
        | Fault::TimeoutRead { .. }
        | Fault::TimeoutSignIn { .. }
        | Fault::Internal { .. } => Err(error),
        _ => Ok(Probe::Yes {
            certainty: Certainty::Possible,
            why,
        }),
    }
}

pub(crate) async fn connect(
    call: Call<'_>,
    asked: &Target,
    known: &Known,
) -> Result<Connected, DriverError> {
    call.report.step(Step::Find, StepState::Running);
    let target = target(call, asked, known);
    let signing_in = async {
        let camera = Camera::connect(&target).await?;
        let device = OnvifDevice::open(camera.clone(), target.login.clone()).await?;
        Ok::<_, Failure>((camera, device))
    };
    let signing_in = async { signing_in.await.map_err(|failure| failed(failure, call)) };
    let (camera, device) = within(call, "signing in", Step::SignIn, signing_in).await?;
    let way = Way {
        encrypted: camera.certificate().is_some(),
        sign_in: camera.sign_in(),
    };
    let done = |step, found| call.report.step(step, StepState::Done(found));
    done(Step::Find, vec![("address", call.at.address.clone())]);
    let encrypted = if way.encrypted { "yes" } else { "no" };
    done(Step::Secure, vec![("encrypted", encrypted.to_owned())]);
    done(Step::Identify, vec![("protocol", "ONVIF".to_owned())]);
    done(Step::SignIn, vec![("sign_in", way.sign_in.to_string())]);
    let warnings = warnings(&camera, asked.login.as_ref(), &device.layout().profiles);
    Ok(Connected {
        device: Arc::new(device),
        way,
        certificate: camera.certificate().cloned(),
        warnings,
    })
}

fn warnings(camera: &Camera, login: Option<&Login>, profiles: &[Profile]) -> Vec<Warning> {
    let mut warnings = Vec::new();
    if let Some(why) = camera.open_because() {
        warnings.push(Warning::OpenControl {
            reason: why.to_owned(),
        });
    }
    warnings.push(Warning::OpenVideo {
        reason: OPEN_VIDEO.to_owned(),
    });
    if let (Some(_), SignIn::Basic, Some(login)) = (camera.open_because(), camera.sign_in(), login)
    {
        warnings.push(Warning::OpenPassword {
            user: login.user.clone(),
        });
    }
    let all = profiles.iter();
    let watched = all.filter(|one| !metadata::is_ours(&one.name));
    warnings.extend(watched.filter_map(|profile| {
        let distance = profile.encoder.as_ref()?.key_frame_distance()?;
        (distance.as_secs_f32() > FAR_SECONDS).then(|| Warning::KeyFramesFar {
            stream: profile.name.clone(),
            seconds: distance.as_secs_f32().round() as u32,
        })
    }));
    warnings
}
