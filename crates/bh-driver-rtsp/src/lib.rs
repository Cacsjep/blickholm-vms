//! The generic RTSP driver: any camera whose stream has an address, without ONVIF or a maker's
//! own interface. It may use `bh-driver`, `bh-media`, `bh-model`, `bh-rtsp` and the timer of
//! `tokio`.
//!
//! RTSP tells which streams there are and nothing of the device: model, firmware, serial number,
//! MAC, sensors, inputs and outputs stay unknown, and so does whether the device has PTZ, events
//! or settings. The paths of the streams are typed by a person, so a driver is made for them:
//! [`RtspDriver::new`].
//!
//! Encrypted RTSP ([`RtspDriver::through_tls`]) is a way for everything: a device that is signed
//! in to openly has no certificate to be remembered, so it gives no encrypted stream either.

mod device;
mod keys;
mod session;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use bh_driver::{
    About, Answer, CONNECT_LIMIT, Call, Certainty, Connected, Driver, DriverError, Fault, Found,
    Known, Login, Probe, STEP_LIMIT, Search, SignIn, Step, StepState, Target, Warning, Way,
};
use bh_model::fingerprint::Fingerprint;
use bh_rtsp::{Described, Limits, RtspUrl, SECURE_PORT, Transport, UrlError};
use tokio::time::timeout;

use device::RtspDevice;

const PORT: u16 = 554;
/// Of a camera's web page, where nobody says another one.
const HTTP_PORT: u16 = 80;
/// The key of a stream holds its path, and a key has at most 256 characters.
const MAX_PATH: usize = 240;

/// What signing in, reading what is there and the streams go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Through {
    /// RTSP as it is.
    Open,
    /// The port of the camera's web page.
    Http(u16),
    /// The port for encrypted RTSP.
    Tls(u16),
}

/// One for each set of paths. The first path is the one a device is signed in to with.
pub struct RtspDriver {
    paths: Arc<[String]>,
    through: Through,
}

/// Without a path: the camera is asked for `/`.
impl Default for RtspDriver {
    fn default() -> Self {
        Self {
            paths: Arc::new(["/".to_owned()]),
            through: Through::Open,
        }
    }
}

impl RtspDriver {
    /// `paths` such as `/axis-media/media.amp`, with everything behind `?`. Each is a stream.
    pub fn new(paths: &[String]) -> Result<Self, UrlError> {
        let mut known: Vec<String> = Vec::new();
        for path in paths {
            let path = path.trim();
            let slash = if path.starts_with('/') { "" } else { "/" };
            let path = format!("{slash}{path}");
            // A `#` never reaches a camera, and in our keys it has a meaning.
            if path.len() > MAX_PATH || path.contains('#') {
                return Err(UrlError::Path);
            }
            RtspUrl::new("192.0.2.1", PORT, &path)?;
            if !known.contains(&path) {
                known.push(path);
            }
        }
        if known.is_empty() {
            return Ok(Self::default());
        }
        Ok(Self {
            paths: known.into(),
            through: Through::Open,
        })
    }

    /// Everything inside HTTP, for a way that lets nothing else through: signing in and reading
    /// what is there, too. `port` is that of the camera's web page. Its streams are then prepared
    /// with `Transport::Http` only.
    #[must_use]
    pub fn through_http(self, port: u16) -> Self {
        Self {
            through: Through::Http(port),
            ..self
        }
    }

    /// Everything inside TLS, signing in too; `port` is mostly [`SECURE_PORT`]. The streams are
    /// then prepared with `Transport::Tls` only. A device that is known as encrypted is reached
    /// this way without being asked, on the usual port.
    #[must_use]
    pub fn through_tls(self, port: u16) -> Self {
        Self {
            through: Through::Tls(port),
            ..self
        }
    }

    fn first(&self) -> &str {
        self.paths.first().map_or("/", String::as_str)
    }
}

impl Driver for RtspDriver {
    fn about(&self) -> About {
        About {
            id: "rtsp",
            name: "RTSP",
            makers: &[],
            can: &[],
        }
    }

    /// RTSP has no way to search.
    fn discover<'a>(
        &'a self,
        call: Call<'a>,
        _: Search,
        _: &'a (dyn Fn(Found) + Send + Sync),
    ) -> Answer<'a, ()> {
        Box::pin(async move {
            let fault = Fault::DiscoverBlocked {
                network: call.at.address.clone(),
                reason: Some("RTSP cameras do not make themselves known".to_owned()),
            };
            Err(DriverError::new(fault, Step::Find, call.at))
        })
    }

    fn probe<'a>(&'a self, call: Call<'a>, target: &'a Target) -> Answer<'a, Probe> {
        Box::pin(async move {
            call.report.step(Step::Identify, StepState::Running);
            let place = Place::new(target, self.through, &Known::default());
            let probe = match place.look(call, self.first()).await {
                Ok(described) if described.tracks().is_empty() => Probe::Yes {
                    certainty: Certainty::Possible,
                    why: "it speaks RTSP, but has no stream at this path".to_owned(),
                },
                Ok(_) => Probe::Yes {
                    certainty: Certainty::Likely,
                    why: "it describes a stream at this path".to_owned(),
                },
                Err(error) => judge(error)?,
            };
            if let Probe::Yes { .. } = probe {
                let found = vec![("protocol", "RTSP".to_owned())];
                call.report.step(Step::Identify, StepState::Done(found));
            }
            Ok(probe)
        })
    }

    fn connect<'a>(
        &'a self,
        call: Call<'a>,
        target: &'a Target,
        known: &'a Known,
    ) -> Answer<'a, Connected> {
        Box::pin(async move {
            call.report.step(Step::Find, StepState::Running);
            let place = Place::new(target, self.through, known);
            let described = place.look(call, self.first()).await?;
            let certificate = described.certificate().cloned();
            let way = Way {
                encrypted: certificate.is_some(),
                sign_in: described.sign_in(),
            };
            if let Some(before) = known.way
                && way.is_weaker_than(before)
            {
                // It is encrypted when it was before (`Place::new`), so this is the sign-in.
                let fault = Fault::AuthWeaker {
                    before: before.sign_in,
                    now: way.sign_in,
                };
                return Err(DriverError::new(fault, Step::SignIn, call.at));
            }
            let port = match place.through {
                Through::Open => place.port,
                Through::Http(port) | Through::Tls(port) => port,
            };
            let found = vec![("port", port.to_string())];
            call.report.step(Step::Find, StepState::Done(found));
            if way.encrypted {
                let found = vec![("encrypted", "yes".to_owned())];
                call.report.step(Step::Secure, StepState::Done(found));
            }
            let signed = vec![("sign_in", way.sign_in.to_string())];
            call.report.step(Step::SignIn, StepState::Done(signed));
            let warnings = warnings(way, target.login.as_ref());
            // What is signed in to later may not be weaker than now, nor another device.
            let place = Place {
                certificate: certificate.clone(),
                before: Some(way.sign_in),
                ..place
            };
            Ok(Connected {
                device: Arc::new(RtspDevice::new(place, Arc::clone(&self.paths))),
                way,
                certificate,
                warnings,
            })
        })
    }
}

/// What a failed look at a device says about it. An error stays one when nothing is known of
/// what is there.
fn judge(error: DriverError) -> Result<Probe, DriverError> {
    let why = error.api_error().error;
    match error.fault() {
        Fault::NetPortClosed { .. } | Fault::ProtocolOther { .. } => Ok(Probe::No { why }),
        Fault::NetUnreachable
        | Fault::NetNameUnknown { .. }
        | Fault::NetLost { .. }
        | Fault::TimeoutConnect { .. }
        | Fault::TimeoutTls { .. }
        | Fault::TimeoutRead { .. }
        | Fault::Internal { .. } => Err(error),
        // It answered, if only to refuse.
        _ => Ok(Probe::Yes {
            certainty: Certainty::Possible,
            why,
        }),
    }
}

fn warnings(way: Way, login: Option<&Login>) -> Vec<Warning> {
    if way.encrypted {
        return Vec::new();
    }
    let mut warnings = vec![Warning::OpenVideo {
        reason: "RTSP is used without encryption".to_owned(),
    }];
    if let (SignIn::Basic, Some(login)) = (way.sign_in, login) {
        warnings.push(Warning::OpenPassword {
            user: login.user.clone(),
        });
    }
    warnings
}

/// The device behind the address of a call.
#[derive(Clone)]
struct Place {
    port: u16,
    login: Option<Login>,
    /// A weaker way to sign in than this is refused.
    before: Option<SignIn>,
    /// Of a device that is known by it. Another one is refused before anything is sent.
    certificate: Option<Fingerprint>,
    through: Through,
}

impl Place {
    /// `None` for a transport that is not taken: RTSP inside HTTPS, which `bh-rtsp` does not
    /// speak, and what does not go the way of the device. So an encrypted one never turns open.
    fn ours(&self, asked: bh_driver::Transport) -> Option<Transport> {
        use bh_driver::Transport as Asked;
        match (self.through, asked) {
            (Through::Tls(port), Asked::Tls) => Some(Transport::Secure { port }),
            (Through::Http(port), Asked::Http) => Some(Transport::Http { port }),
            (Through::Open, Asked::Http) => Some(Transport::Http { port: HTTP_PORT }),
            (Through::Open, Asked::Udp) => Some(Transport::Udp),
            (Through::Open, Asked::Tcp) => Some(Transport::Tcp),
            _ => None,
        }
    }

    /// What a refusal offers instead.
    fn offered(&self) -> Vec<bh_driver::Transport> {
        use bh_driver::Transport::{Http, Tcp, Tls, Udp};
        let mut all = vec![Tls, Udp, Tcp, Http];
        all.retain(|asked| self.ours(*asked).is_some());
        all
    }

    /// A device that is known as encrypted is never asked openly, whatever the driver is set to.
    fn new(target: &Target, through: Through, known: &Known) -> Self {
        let encrypted = known.certificate.is_some() || known.way.is_some_and(|way| way.encrypted);
        let through = match through {
            Through::Open | Through::Http(_) if encrypted => Through::Tls(SECURE_PORT),
            through => through,
        };
        Self {
            port: target.port.unwrap_or(PORT),
            login: target.login.clone(),
            before: known.way.map(|way| way.sign_in),
            certificate: known.certificate.clone(),
            through,
        }
    }

    /// Reads what is at a path. No stream is set up, so the transport does not matter.
    async fn look(&self, call: Call<'_>, path: &str) -> Result<Described, DriverError> {
        let transport = match self.through {
            Through::Open => Transport::Tcp,
            Through::Http(port) => Transport::Http { port },
            Through::Tls(port) => Transport::Secure { port },
        };
        self.describe(call, path, transport).await
    }

    /// Connects to one path, signs in and reads what is there, within the limit of the call.
    async fn describe(
        &self,
        call: Call<'_>,
        path: &str,
        transport: Transport,
    ) -> Result<Described, DriverError> {
        let url = RtspUrl::new(&call.at.address, self.port, path).map_err(|error| {
            let fault = match error {
                UrlError::Port => Fault::NetPortClosed { port: self.port },
                _ => Fault::NetNameUnknown {
                    name: call.at.address.clone(),
                },
            };
            DriverError::new(fault, Step::Find, call.at)
        })?;
        let target = bh_rtsp::Target {
            stream: keys::name(path),
            url,
            login: self.login.clone(),
            before: self.before,
            transport,
            limits: Limits {
                connect: CONNECT_LIMIT.min(call.limit),
                answer: STEP_LIMIT.min(call.limit),
                silence: STEP_LIMIT,
            },
            at: call.at.clone(),
        };
        let connecting = async {
            match transport {
                Transport::Secure { .. } => {
                    bh_rtsp::connect_secure(target, self.certificate.as_ref()).await
                }
                _ => bh_rtsp::connect(target).await,
            }
        };
        within(call, "DESCRIBE", Step::ReadStreams, connecting).await
    }
}

/// Ends a step with the limit of its call.
async fn within<T>(
    call: Call<'_>,
    asked: &str,
    step: Step,
    work: impl Future<Output = Result<T, DriverError>>,
) -> Result<T, DriverError> {
    // The limits inside are the same and say more, so they come first.
    let grace = Duration::from_millis(200);
    let done = timeout(call.limit.saturating_add(grace), work).await;
    done.unwrap_or_else(|_| {
        let fault = Fault::TimeoutRead {
            asked: asked.to_owned(),
            seconds: u32::try_from(call.limit.as_secs()).unwrap_or(u32::MAX),
        };
        Err(DriverError::new(fault, step, call.at))
    })
}
