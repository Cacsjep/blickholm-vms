//! A camera that is signed in to. Each question has a connection of its own, and so has each
//! stream.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_driver::{
    Answer, Call, Clock, Description, Device, DriverError, Events, Fault, Health, Login, Outputs,
    Ptz, Session, Settings, SignIn, Sink, Step, StepState, Transport,
};
use bh_model::fingerprint::Fingerprint;
use bh_onvif::{Camera, Failure, Profile, Service};
use bh_rtsp::{SECURE_PORT, TrackKind};

use crate::carried::carried;
use crate::errors::{error, within};
use crate::ptz::{self, Head};
use crate::relays::{self, Relay};
use crate::session::{Asked, StreamSession};
use crate::{describe, keys};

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
        (named, transport): (Transport, bh_rtsp::Transport),
        sink: Arc<dyn Sink>,
    ) -> Result<StreamSession, DriverError> {
        let failed = |failure| self.no_stream(failure, call);
        let (profile, kind) = self.carrier(stream).await.map_err(failed)?;
        let address = self.camera.stream_address(&profile, named).await;
        let address = address.map_err(failed)?;
        let name = match kind {
            TrackKind::Video => self.layout().profile(&profile).map(|one| one.name.clone()),
            _ => None,
        };
        let asked = Asked {
            profile,
            kind,
            address,
            transport,
            name: name.unwrap_or_else(|| stream.to_owned()),
            login: self.login.clone(),
            before: *locked(&self.stream_way),
            certificate: locked(&self.certificate).clone(),
        };
        let ready = StreamSession::prepare(call, &self.camera, asked, sink);
        let (session, (way, shown)) = ready.await?;
        if way == SignIn::Basic && shown.is_none() {
            bh_log::warn!(
                "{}: its video takes the login only unprotected (basic)",
                call.at.address
            );
        }
        *locked(&self.stream_way) = Some(way);
        if let Some(shown) = shown {
            // Of two first streams at a time the earlier one counts.
            locked(&self.certificate).get_or_insert(shown);
        }
        Ok(session)
    }

    /// The profile whose address has the stream. Sound and metadata have none of their own: they
    /// come from a profile that carries them. Without one the key is looked for as a profile,
    /// and the camera says that there is none.
    async fn carrier(&self, stream: &str) -> Result<(String, TrackKind), Failure> {
        let (kind, token) = if let Some(token) = stream.strip_prefix(keys::MICROPHONE) {
            (TrackKind::Sound, token)
        } else if let Some(token) = stream.strip_prefix(keys::METADATA) {
            (TrackKind::Metadata, token)
        } else {
            return Ok((stream.to_owned(), TrackKind::Video));
        };
        let profiles = carried(&self.camera).await?;
        let mut profiles = profiles.into_iter();
        let found = profiles.find(|profile| match kind {
            TrackKind::Sound => profile.has("AudioEncoder") && profile.hears(token),
            _ => profile.has_metadata(token),
        });
        let profile = found.map_or_else(|| stream.to_owned(), |found| found.profile);
        Ok((profile, kind))
    }

    /// The camera does not say what it has instead; we know that.
    fn no_stream(&self, mut failure: Failure, call: Call<'_>) -> DriverError {
        if let Fault::StreamProfileMissing { offered, .. } = &mut failure.fault
            && offered.is_empty()
        {
            let layout = self.layout();
            let names = layout.profiles.iter().filter(|one| one.encoder.is_some());
            *offered = names.map(|one| one.name.clone()).collect();
        }
        error(failure, Step::SetUp, call.at)
    }
}

fn locked<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An answer that is none, or a "no", counts as nothing there: the description says why.
fn lenient<T>(asked: Result<Vec<T>, Failure>) -> Result<Vec<T>, Failure> {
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
    /// `Running` then names TCP and says why. Sound and metadata are
    /// prepared by their keys, too.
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
                offered: vec![Transport::Udp, Transport::Tcp, Transport::Tls],
            };
            let usual: &[Transport] = &[Transport::Udp];
            let transports = if transports.is_empty() {
                usual
            } else {
                transports
            };
            for named in transports.iter().copied() {
                // RTSP inside HTTPS is not built, and HTTP needs a port nobody gives us.
                let ours = match named {
                    Transport::Udp => bh_rtsp::Transport::Udp,
                    Transport::Tcp => bh_rtsp::Transport::Tcp,
                    // The address of the stream may name another port.
                    Transport::Tls => bh_rtsp::Transport::Secure { port: SECURE_PORT },
                    Transport::Https | Transport::Http => continue,
                };
                match self
                    .ready(call, stream, (named, ours), Arc::clone(&sink))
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
