//! Whether an ONVIF camera answers, and signing in to it.

use std::sync::Arc;

use bh_driver::{
    Call, Certainty, Connected, DriverError, Fault, Known, Login, Probe, SignIn, Step, StepState,
    Target, Warning, Way,
};
use bh_onvif::{Camera, Failure, Profile};

use crate::device::OnvifDevice;
use crate::errors::{error, is_sign_in, step_of, within};

/// Key frames further apart than this are worth a warning.
const FAR_SECONDS: f32 = 4.0;
const NO_TLS: &str = "HTTPS is not spoken by the ONVIF driver yet";

fn target(call: Call<'_>, target: &Target, before: Option<SignIn>) -> bh_onvif::Target {
    bh_onvif::Target {
        host: call.at.address.clone(),
        port: target.port,
        login: target.login.clone(),
        before,
    }
}

/// The step follows from what failed.
fn failed(failure: Failure, call: Call<'_>) -> DriverError {
    let step = step_of(&failure.fault);
    error(failure, step, call.at)
}

pub(crate) async fn probe(call: Call<'_>, asked: &Target) -> Result<Probe, DriverError> {
    call.report.step(Step::Identify, StepState::Running);
    let target = target(call, asked, None);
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
    // Asked before anything is sent: whoever stands in between would get the login.
    if known.certificate.is_some() || known.way.is_some_and(|way| way.encrypted) {
        let fault = Fault::TlsRefused {
            reason: Some(NO_TLS.to_owned()),
        };
        return Err(DriverError::new(fault, Step::Secure, call.at));
    }
    let target = target(call, asked, known.way.map(|way| way.sign_in));
    let signing_in = async {
        let camera = Camera::connect(&target).await?;
        let device = OnvifDevice::open(camera.clone(), target.login.clone()).await?;
        Ok::<_, Failure>((camera, device))
    };
    let signing_in = async { signing_in.await.map_err(|failure| failed(failure, call)) };
    let (camera, device) = within(call, "signing in", Step::SignIn, signing_in).await?;
    let way = Way {
        encrypted: false,
        sign_in: camera.sign_in(),
    };
    let done = |step, found| call.report.step(step, StepState::Done(found));
    done(Step::Find, vec![("address", call.at.address.clone())]);
    done(Step::Secure, vec![("encrypted", "no".to_owned())]);
    done(Step::Identify, vec![("protocol", "ONVIF".to_owned())]);
    done(Step::SignIn, vec![("sign_in", way.sign_in.to_string())]);
    let warnings = warnings(way.sign_in, asked.login.as_ref(), &device.layout().profiles);
    Ok(Connected {
        device: Arc::new(device),
        way,
        certificate: None,
        warnings,
    })
}

fn warnings(sign_in: SignIn, login: Option<&Login>, profiles: &[Profile]) -> Vec<Warning> {
    let reason = || NO_TLS.to_owned();
    let mut warnings = vec![
        Warning::OpenControl { reason: reason() },
        Warning::OpenVideo { reason: reason() },
    ];
    if let (SignIn::Basic, Some(login)) = (sign_in, login) {
        warnings.push(Warning::OpenPassword {
            user: login.user.clone(),
        });
    }
    warnings.extend(profiles.iter().filter_map(|profile| {
        let distance = profile.encoder.as_ref()?.key_frame_distance()?;
        (distance.as_secs_f32() > FAR_SECONDS).then(|| Warning::KeyFramesFar {
            stream: profile.name.clone(),
            seconds: distance.as_secs_f32().round() as u32,
        })
    }));
    warnings
}
