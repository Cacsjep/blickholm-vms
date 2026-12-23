//! A camera that is signed in to. Each question has a connection of its own, and so has each
//! stream.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_driver::{
    Answer, Call, Clock, Description, Device, DriverError, Events, Fault, Health, Login, Outputs,
    Ptz, Session, Settings, SignIn, Sink, Step, StepState, Transport,
};
use bh_model::fingerprint::Fingerprint;
use bh_onvif::{Camera, Failure, Profile, Service};
use bh_rtsp::{TrackKind, encrypted_ways};

use crate::carried::{Carried, carried};
use crate::errors::{error, within};
use crate::ptz::{self, Head};
use crate::relays::{self, Relay};
use crate::session::{Asked, StreamSession, Through};
use crate::{describe, keys, metadata};

/// What the camera has, as it was last read.
#[derive(Debug, Clone, Default)]
pub(crate) struct Layout {
    pub profiles: Vec<Profile>,
    pub heads: Vec<Head>,
    pub relays: Vec<Relay>,
}

impl Layout {
    /// The tokens of the sensors, each once, in the order of the profiles.
    pub fn sensors(&self) -> Vec<&str> {
        let mut sensors: Vec<&str> = Vec::new();
        for source in self.profiles.iter().filter_map(|one| one.source.as_ref()) {
            if !sensors.contains(&source.sensor.as_str()) {
                sensors.push(&source.sensor);
            }
        }
        sensors
    }

    pub fn profile(&self, token: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.token == token)
    }

    /// What can move this sensor.
    pub fn head(&self, sensor: &str) -> Option<&Head> {
        self.heads.iter().find(|head| {
            let source = self
                .profile(&head.profile)
                .and_then(|one| one.source.as_ref());
            source.is_some_and(|source| source.sensor == sensor)
        })
    }
}

pub(crate) struct OnvifDevice {
    pub(crate) camera: Camera,
    login: Option<Login>,
    layout: Mutex<Layout>,
    /// How the last stream was signed in to. A weaker way after it is refused.
    stream_way: Mutex<Option<SignIn>>,
    /// One for the whole device, HTTPS and RTSPS: a camera shows the same on both, and a person
    /// confirms a device, not its ports. Another one on the RTSP port is `Fault::TlsChanged`.
    /// Without HTTPS it is that of the first encrypted stream, for as long as we are connected.
    certificate: Mutex<Option<Fingerprint>>,
    /// The encrypted way that worked for the last stream.
    encrypted_way: Mutex<Option<bh_rtsp::Transport>>,
}

impl OnvifDevice {
    /// Reads at once what decides which functions the device hands out.
    pub async fn open(camera: Camera, login: Option<Login>) -> Result<Self, Failure> {
        let profiles = lenient(camera.profiles().await)?;
        let heads = if camera.has(ptz::SERVICE) {
            lenient(ptz::heads(&camera).await)?
        } else {
            Vec::new()
        };
        let relays = lenient(relays::relays(&camera).await)?;
        let certificate = Mutex::new(camera.certificate().cloned());
        Ok(Self {
            camera,
            login,
            layout: Mutex::new(Layout {
                profiles,
                heads,
                relays,
            }),
            stream_way: Mutex::new(None),
            certificate,
            encrypted_way: Mutex::new(None),
        })
    }

    pub fn layout(&self) -> Layout {
        locked(&self.layout).clone()
    }

    pub fn learn(&self, change: impl FnOnce(&mut Layout)) {
        change(&mut locked(&self.layout));
    }

    async fn ready(
        &self,
        call: Call<'_>,
        stream: &str,
        named: Transport,
        through: Through,
        sink: Arc<dyn Sink>,
    ) -> Result<StreamSession, DriverError> {
        let failed = |failure| self.no_stream(failure, call);
        let carrier = self.carrier(stream).await.map_err(failed)?;
        let opened = self.open_at(call, &carrier, named, through, Arc::clone(&sink));
        let error = match opened.await {
            Err(error) if carrier.kind == TrackKind::Metadata && is_no_stream(error.fault()) => {
                error
            }
            opened => return opened,
        };
        match metadata::add_video(&self.camera, &carrier.profile).await {
            Ok(true) => self.open_at(call, &carrier, named, through, sink).await,
            Ok(false) => Err(error),
            Err(failure) => {
                bh_log::info!("{}: no encoder for metadata: {failure}", call.at.address);
                Err(error)
            }
        }
    }

    async fn open_at(
        &self,
        call: Call<'_>,
        carrier: &Carrier,
        named: Transport,
        through: Through,
        sink: Arc<dyn Sink>,
    ) -> Result<StreamSession, DriverError> {
        let failed = |failure| self.no_stream(failure, call);
        let profile = &carrier.profile;
        let mut address = self.camera.stream_address(profile, named).await;
        // One that does not know the tunnel by name may have it, or the other way, all the same.
        if named == Transport::Https
            && let Err(failure) = &address
            && (failure.is_answer()
                || matches!(failure.fault, Fault::StreamTransportRefused { .. }))
        {
            address = self.camera.stream_address(profile, Transport::Tls).await;
        }
        let address = address.map_err(failed)?;
        let asked = Asked {
            profile: profile.clone(),
            kind: carrier.kind,
            address,
            through,
            name: carrier.name.clone(),
            login: self.login.clone(),
            before: *locked(&self.stream_way),
            certificate: locked(&self.certificate).clone(),
        };
        let ready = StreamSession::prepare(call, &self.camera, asked, sink);
        let (session, shown) = ready.await?;
        if shown.sign_in == SignIn::Basic && shown.certificate.is_none() {
            bh_log::warn!(
                "{}: its video takes the login only unprotected (basic)",
                call.at.address
            );
        }
        *locked(&self.stream_way) = Some(shown.sign_in);
        if let Some(certificate) = shown.certificate {
            // Of two first streams at a time the earlier one counts.
            locked(&self.certificate).get_or_insert(certificate);
            *locked(&self.encrypted_way) = Some(shown.transport);
        }
        Ok(session)
    }

    /// The two encrypted ways as one, whichever of them was asked for: which one a camera has is
    /// not for a person to know. The address is asked for by the name of the first.
    fn encrypted(&self) -> (Transport, Through) {
        let https = self.camera.https_port();
        let named = if https.is_some() {
            Transport::Https
        } else {
            Transport::Tls
        };
        let through = Through::Encrypted {
            ways: encrypted_ways(https),
            worked: *locked(&self.encrypted_way),
        };
        (named, through)
    }

    /// The profile whose address has the stream. Sound comes from one that carries it, metadata
    /// from the one of ours for it.
    async fn carrier(&self, stream: &str) -> Result<Carrier, Failure> {
        if let Some(token) = stream.strip_prefix(keys::MICROPHONE) {
            let all = carried(&self.camera).await?;
            let hears = |one: &&Carried| one.has("AudioEncoder") && one.hears(token);
            let Some(found) = all.iter().find(hears) else {
                return Err(Carried::none(format!("one with sound of {stream}"), &all));
            };
            return Ok(Carrier {
                profile: found.profile.clone(),
                kind: TrackKind::Sound,
                name: format!("sound of {}", found.name),
            });
        }
        if let Some(token) = stream.strip_prefix(keys::METADATA) {
            let source = self.sensor(&keys::key(keys::SENSOR, token));
            let (profile, name) = metadata::profile(&self.camera, token, source).await?;
            return Ok(Carrier {
                profile,
                kind: TrackKind::Metadata,
                name: format!("metadata of {name}"),
            });
        }
        let name = self.layout().profile(stream).map(|one| one.name.clone());
        Ok(Carrier {
            profile: stream.to_owned(),
            kind: TrackKind::Video,
            name: name.unwrap_or_else(|| stream.to_owned()),
        })
    }

    /// The camera does not say what it has instead; we know that.
    fn no_stream(&self, mut failure: Failure, call: Call<'_>) -> DriverError {
        if let Fault::StreamProfileMissing { offered, .. } = &mut failure.fault
            && offered.is_empty()
        {
            let layout = self.layout();
            let names = layout.profiles.iter().filter(|one| one.encoder.is_some());
            *offered = names.map(|one| one.name.clone()).collect();
            if offered.is_empty() {
                offered.push("no profile with video".to_owned());
            }
        }
        error(failure, Step::SetUp, call.at)
    }
}

/// Where a stream comes from.
struct Carrier {
    profile: String,
    /// Which of the streams at its address.
    kind: TrackKind,
    /// What a person reads.
    name: String,
}

/// The camera answers, but has no stream there: a profile without video may be too little for it.
fn is_no_stream(fault: &Fault) -> bool {
    matches!(
        fault,
        Fault::StreamProfileMissing { .. }
            | Fault::StreamAddressWrong { .. }
            | Fault::StreamCodecUnsupported { .. }
            | Fault::FunctionMissing { .. }
            | Fault::DeviceFault { .. }
            | Fault::Unexpected { .. }
            | Fault::AnswerNotUnderstood { .. }
    )
}

fn locked<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An answer that is none, or a "no", counts as nothing there: the description says why.
pub(crate) fn lenient<T>(asked: Result<Vec<T>, Failure>) -> Result<Vec<T>, Failure> {
    match asked {
        Err(failure)
            if failure.is_answer() || matches!(failure.fault, Fault::AuthRightMissing { .. }) =>
        {
            Ok(Vec::new())
        }
        asked => asked,
    }
}

impl Device for OnvifDevice {
    fn describe<'a>(&'a self, call: Call<'a>) -> Answer<'a, Description> {
        let work = describe::describe(self, call);
        Box::pin(within(call, "what it has", Step::ReadDevice, work))
    }

    /// ONVIF tells nothing of it. The camera is asked something that needs the login, so one
    /// that is away or has another password is an error.
    fn health<'a>(&'a self, call: Call<'a>) -> Answer<'a, Health> {
        let work = async move {
            let asked = self.camera.scopes().await;
            asked.map_err(|failure| error(failure, Step::InUse, call.at))?;
            Ok(Health::default())
        };
        Box::pin(within(call, "GetScopes", Step::InUse, work))
    }

    /// Without `transports` UDP is used. It changes to TCP by itself when no packet arrives;
    /// `Running` then names TCP and says why. `Tls` and `Https` are one try that takes what the
    /// camera has. Sound and metadata are prepared by their keys, too.
    fn prepare<'a>(
        &'a self,
        call: Call<'a>,
        stream: &'a str,
        transports: &'a [Transport],
        sink: Arc<dyn Sink>,
    ) -> Answer<'a, Box<dyn Session>> {
        let work = async move {
            call.report.step(Step::SetUp, StepState::Running);
            let mut refused = Fault::StreamTransportRefused {
                asked: transports.first().copied().unwrap_or(Transport::Udp),
                offered: vec![
                    Transport::Udp,
                    Transport::Tcp,
                    Transport::Tls,
                    Transport::Https,
                ],
            };
            let usual: &[Transport] = &[Transport::Udp];
            let transports = if transports.is_empty() {
                usual
            } else {
                transports
            };
            let mut was_encrypted = false;
            for named in transports.iter().copied() {
                let (named, through) = match named {
                    Transport::Udp => (named, Through::Open(bh_rtsp::Transport::Udp)),
                    Transport::Tcp => (named, Through::Open(bh_rtsp::Transport::Tcp)),
                    Transport::Tls | Transport::Https if !was_encrypted => {
                        was_encrypted = true;
                        self.encrypted()
                    }
                    // Nobody gives us the port for HTTP.
                    Transport::Tls | Transport::Https | Transport::Http => continue,
                };
                match self
                    .ready(call, stream, named, through, Arc::clone(&sink))
                    .await
                {
                    Ok(session) => {
                        let done = StepState::Done(session.found());
                        call.report.step(Step::SetUp, done);
                        return Ok(Box::new(session) as Box<dyn Session>);
                    }
                    Err(error) => match error.fault() {
                        Fault::StreamTransportRefused { .. } => refused = error.fault().clone(),
                        _ => return Err(error),
                    },
                }
            }
            Err(DriverError::new(refused, Step::SetUp, call.at))
        };
        Box::pin(within(call, "SETUP", Step::SetUp, work))
    }

    fn settings(&self) -> Option<&dyn Settings> {
        Some(self)
    }

    fn events(&self) -> Option<&dyn Events> {
        self.camera
            .has(Service::Events)
            .then_some(self as &dyn Events)
    }

    fn ptz(&self) -> Option<&dyn Ptz> {
        (!self.layout().heads.is_empty()).then_some(self as &dyn Ptz)
    }

    fn outputs(&self) -> Option<&dyn Outputs> {
        (!self.layout().relays.is_empty()).then_some(self as &dyn Outputs)
    }

    fn clock(&self) -> Option<&dyn Clock> {
        Some(self)
    }
}
