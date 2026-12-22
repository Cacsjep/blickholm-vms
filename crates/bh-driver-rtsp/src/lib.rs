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
use bh_rtsp::{
    Described, HTTPS_PORT, Limits, RtspUrl, SECURE_PORT, Transport, UrlError, encrypted_ways,
};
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
    /// RTSPS or the tunnel through HTTPS, whichever the camera has, in this order.
    Tls([Transport; 2]),
}

/// A port that a person typed may be that of either, unless it is the usual one of one.
fn encrypted_at(port: u16) -> Through {
    Through::Tls(match port {
        SECURE_PORT => encrypted_ways(None),
        HTTPS_PORT => encrypted_ways(Some(port)),
        _ => [Transport::Secure { port }, Transport::Https { port }],
    })
}

impl Through {
    /// The way that worked comes first from now on.
    fn starting_with(self, worked: Transport) -> Self {
        match self {
            Self::Tls([first, second]) if second == worked => Self::Tls([second, first]),
            other => other,
        }
    }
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

    /// Everything inside TLS, signing in too: RTSPS or RTSP over HTTPS, whichever the camera has.
    /// With [`SECURE_PORT`] or [`HTTPS_PORT`] that way is tried first and then the other at its
    /// usual port; with any other port, both at that. The streams are then prepared with
    /// `Transport::Tls` and `Transport::Https` only, so both have to be asked for.
    ///
    /// Only here the certificate of `Known` counts, and it always does. Without this the device
    /// is asked openly, also one that was encrypted before: a person set it so.
    #[must_use]
    pub fn through_tls(self, port: u16) -> Self {
        Self {
            through: encrypted_at(port),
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
            // Encrypted or not is what a person set, so only the sign-in is compared.
            if let Some(before) = known.way
                && way.sign_in < before.sign_in
            {
                let fault = Fault::AuthWeaker {
                    before: before.sign_in,
                    now: way.sign_in,
                };
                return Err(DriverError::new(fault, Step::SignIn, call.at));
            }
            let port = match described.transport() {
                Transport::Udp | Transport::Tcp => place.port,
                Transport::Http { port }
                | Transport::Https { port }
                | Transport::Secure { port } => port,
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
                through: place.through.starting_with(described.transport()),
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
        Fault::NetPortClosed { .. } | Fault::ProtocolOther { .. } | Fault::TlsRefused { .. } => {
            Ok(Probe::No { why })
        }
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
    /// Of a device that is known by it. On an encrypted way another one is refused before
    /// anything is sent; an open way has none.
    certificate: Option<Fingerprint>,
    through: Through,
}

impl Place {
    /// What to use when one of `asked` is wanted: the first that goes the way of the device, or
    /// of an encrypted one all that do, to be tried. Empty: none does, so an encrypted device
    /// never turns open.
    fn ours(&self, asked: &[bh_driver::Transport]) -> Vec<Transport> {
        use bh_driver::Transport as Asked;
        let open = |asked: &Asked| match (self.through, asked) {
            (Through::Http(port), Asked::Http) => Some(Transport::Http { port }),
            (Through::Open, Asked::Http) => Some(Transport::Http { port: HTTP_PORT }),
            (Through::Open, Asked::Udp) => Some(Transport::Udp),
            (Through::Open, Asked::Tcp) => Some(Transport::Tcp),
            _ => None,
        };
        match self.through {
            Through::Tls(ways) => {
                let mut ways = ways.to_vec();
                ways.retain(|way| asked.contains(&way.named()));
                ways
            }
            _ => asked.iter().find_map(open).into_iter().collect(),
        }
    }

    /// What a refusal offers instead.
    fn offered(&self) -> Vec<bh_driver::Transport> {
        use bh_driver::Transport::{Http, Https, Tcp, Tls, Udp};
        let mut all = vec![Tls, Https, Udp, Tcp, Http];
        all.retain(|asked| !self.ours(&[*asked]).is_empty());
        all
    }

    fn new(target: &Target, through: Through, known: &Known) -> Self {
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
        let ways = match self.through {
            Through::Open => vec![Transport::Tcp],
            Through::Http(port) => vec![Transport::Http { port }],
            Through::Tls(ways) => ways.to_vec(),
        };
        self.describe(call, path, &ways).await
    }

    /// Connects to one path, signs in and reads what is there, within the limit of the call.
    /// `ways` is what `ours` or `look` gives: one, or encrypted ones to be tried.
    async fn describe(
        &self,
        call: Call<'_>,
        path: &str,
        ways: &[Transport],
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
            transport: ways.first().copied().unwrap_or_default(),
            limits: Limits {
                connect: CONNECT_LIMIT.min(call.limit),
                answer: STEP_LIMIT.min(call.limit),
                silence: STEP_LIMIT,
            },
            at: call.at.clone(),
        };
        let connecting = async {
            match self.through {
                Through::Tls(_) => {
                    bh_rtsp::connect_encrypted(target, ways, self.certificate.as_ref()).await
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
