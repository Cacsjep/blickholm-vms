//! A camera we ask: signing in, and the one way every question takes.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bh_driver::{ClockReading, DigestSession, Fault, Login, STEP_LIMIT, SignIn};
use bh_media::UtcMicros;
use bh_model::fingerprint::Fingerprint;

use crate::address::{Door, Lock, Place};
use crate::device::{self, DEVICE_PATH, Information, Places, Scopes};
use crate::door::{self, Look};
use crate::fault::Failure;
use crate::http;
use crate::judge::{Verdict, judge, late_sign_in, no_onvif};
use crate::read::Reader;
use crate::sign::{Offer, Signature, Signing, random};
use crate::soap::{Question, Service};

/// After a refusal the clock counts as moved when it is off by more than this, in microseconds.
const CLOCK_MOVED: u64 = 5_000_000;
/// An unsigned question, a signed one, and one more with a new number or time.
const MAX_TRIES: usize = 4;

/// Where a camera is and how to sign in to it.
#[derive(Debug, Clone)]
pub struct Target {
    /// Name or IP address, without a port.
    pub host: String,
    /// `None`: HTTPS on 443, else HTTP on 80. Another port is asked for TLS first, and only 80 is
    /// taken for HTTP at once.
    pub port: Option<u16>,
    pub login: Option<Login>,
    /// The certificate of the last time. Another one now is `Fault::TlsChanged`.
    pub certificate: Option<Fingerprint>,
    /// It was reached over HTTPS the last time. Then, or with a `certificate`, it is never asked
    /// over HTTP: without TLS it is `Fault::TlsLost`, and nothing is sent.
    pub encrypted: bool,
    /// The way of the last time. A weaker one now is `Fault::AuthWeaker`, and nothing is sent.
    pub before: Option<SignIn>,
}

impl Target {
    pub(crate) fn was_encrypted(&self) -> bool {
        self.encrypted || self.certificate.is_some()
    }
}

/// A signed-in camera. Clones share the sign-in. Each question has a connection of its own, so
/// one that waits, such as for events, never holds up another.
#[derive(Clone)]
pub struct Camera(Arc<Inner>);

struct Inner {
    target: Target,
    door: Door,
    signing: Mutex<Signing>,
    places: OnceLock<Places>,
    /// The older media service is used for everything.
    media1: AtomicBool,
    information: OnceLock<Information>,
}

impl fmt::Debug for Camera {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Camera({})", self.0.target.host)
    }
}

impl Camera {
    /// Signs in: over HTTPS if the camera has it, reads the clock without a login, asks without
    /// one which way the camera offers, and only then sends the password in the strongest of them.
    pub async fn connect(target: &Target) -> Result<Self, Failure> {
        let host = &target.host;
        if host.is_empty()
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._:[]%".contains(c))
        {
            return Err(Failure::new(Fault::NetNameUnknown { name: host.clone() }));
        }
        let Look { door, problem } = door::find(target).await?;
        let mut problem = problem.map(Failure::new);
        let mut camera = Self::at(target, door);
        let mut offset = camera.read_offset().await.map_err(no_onvif);
        // Some have only their web page behind HTTPS. No login was sent so far.
        if let Err(failure) = &offset
            && let Some(door) = door::instead(target, &camera.0.door, &failure.fault)
        {
            problem = offset.err();
            camera = Self::at(target, door);
            offset = camera.read_offset().await.map_err(no_onvif);
        }
        let offset = match (offset, problem) {
            // The second way leads nowhere, so what is wrong with the first one counts.
            (Err(failure), Some(problem)) if door::is_silent(&failure.fault) => {
                return Err(problem);
            }
            (offset, _) => offset?,
        };
        // Without a clock to follow, the device is taken to agree with ours.
        camera.signing().offset = offset.unwrap_or(0);
        let information = camera
            .ask(&device::information(), device::read_information)
            .await
            .map_err(late_sign_in)?;
        let places = camera.read_places().await?;
        camera
            .0
            .media1
            .store(places.media2.is_none(), Ordering::Relaxed);
        let _ = camera.0.information.set(information);
        let _ = camera.0.places.set(places);
        Ok(camera)
    }

    fn at(target: &Target, door: Door) -> Self {
        Self(Arc::new(Inner {
            target: target.clone(),
            door,
            signing: Mutex::new(Signing::new()),
            places: OnceLock::new(),
            media1: AtomicBool::new(false),
            information: OnceLock::new(),
        }))
    }

    /// The certificate it showed, to be remembered. `None` when it is reached over HTTP.
    pub fn certificate(&self) -> Option<&Fingerprint> {
        self.0.door.certificate()
    }

    /// The port at which it is reached over HTTPS.
    pub fn https_port(&self) -> Option<u16> {
        self.certificate().map(|_| self.door().port)
    }

    /// Why it is reached over HTTP. `None` over HTTPS.
    pub fn open_because(&self) -> Option<&str> {
        match &self.0.door.lock {
            Lock::Encrypted(_) => None,
            Lock::Open(why) => Some(why),
        }
    }

    /// The way it is signed in to.
    pub fn sign_in(&self) -> SignIn {
        self.signing().way
    }

    /// What the camera is.
    pub fn information(&self) -> Information {
        self.0.information.get().cloned().unwrap_or_default()
    }

    /// Its name and the ONVIF profiles it claims.
    pub async fn scopes(&self) -> Result<Scopes, Failure> {
        self.ask(&device::scopes(), device::read_scopes).await
    }

    /// Both clocks at the same moment. `None`: the camera does not say its time in UTC.
    pub async fn clock(&self) -> Result<Option<ClockReading>, Failure> {
        let device = self.ask(&device::clock(), device::read_clock).await?;
        let server = now()?;
        Ok(device.map(|device| ClockReading { device, server }))
    }

    async fn read_places(&self) -> Result<Places, Failure> {
        let services = match self.ask(&device::services(), device::read_services).await {
            Err(failure) if failure.is_answer() => {
                self.ask(&device::capabilities(), device::read_capabilities)
                    .await?
            }
            services => services?,
        };
        Ok(services.places(self.door()))
    }

    /// Its clock minus ours. `None` when it does not say it, or not without a login.
    async fn read_offset(&self) -> Result<Option<i64>, Failure> {
        let question = device::clock();
        let asked = self
            .once(
                &question,
                Signature::default(),
                STEP_LIMIT,
                device::read_clock,
            )
            .await;
        match asked {
            Ok(Verdict::Answer(time)) => {
                let ours = now()?.get();
                Ok(time.map(|time| time.get().saturating_sub(ours)))
            }
            Ok(Verdict::Refused(_)) => Ok(None),
            // It is an ONVIF device all the same.
            Err(failure) if failure.soap.is_some() => Ok(None),
            Err(failure) => Err(failure),
        }
    }

    /// As it was typed.
    pub fn host(&self) -> &str {
        &self.0.target.host
    }

    pub(crate) fn door(&self) -> &Door {
        &self.0.door
    }

    pub(crate) fn places(&self) -> Option<&Places> {
        self.0.places.get()
    }

    /// It is asked through the older media service, `Service::Media1`.
    pub fn uses_media1(&self) -> bool {
        self.0.media1.load(Ordering::Relaxed)
    }

    /// `false` when the camera has no older media service.
    pub(crate) fn fall_back_to_media1(&self) -> bool {
        let has = self.places().is_some_and(|places| places.media1.is_some());
        if has {
            self.0.media1.store(true, Ordering::Relaxed);
        }
        has
    }

    fn signing(&self) -> MutexGuard<'_, Signing> {
        // Nothing in there is ever left half written.
        self.0
            .signing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn login(&self) -> Option<&Login> {
        self.0.target.login.as_ref()
    }

    pub(crate) async fn ask<T>(&self, question: &Question, read: Reader<T>) -> Result<T, Failure> {
        self.ask_within(question, read, STEP_LIMIT).await
    }

    pub(crate) async fn ask_within<T>(
        &self,
        question: &Question,
        read: Reader<T>,
        limit: Duration,
    ) -> Result<T, Failure> {
        let mut renewed = false;
        let mut detail = String::new();
        for _ in 0..MAX_TRIES {
            let path = self.place(question)?.path;
            let (way, signature) = {
                let now = now()?;
                let mut signing = self.signing();
                let signature = signing.sign(self.login(), &path, now);
                (signing.way, signature.map_err(Failure::new)?)
            };
            match self.once(question, signature, limit, read).await? {
                Verdict::Answer(answer) => {
                    if way != SignIn::None {
                        self.signing().proven = true;
                    }
                    return Ok(answer);
                }
                Verdict::Refused(refusal) => {
                    detail = refusal.detail;
                    let again = match way {
                        SignIn::None => self.choose(refusal.offer, &detail).await.map(|()| true)?,
                        _ if renewed => false,
                        _ => {
                            renewed = true;
                            self.renew(way, refusal.offer).await?
                        }
                    };
                    if !again {
                        break;
                    }
                }
            }
        }
        Err(self.refused(question).with_detail(detail))
    }

    /// Takes the way the camera offers, before a password was sent.
    async fn choose(&self, offer: Offer, detail: &str) -> Result<(), Failure> {
        let fail = |fault| Failure::new(fault).with_detail(detail.to_owned());
        if self.login().is_none() {
            return Err(fail(Fault::AuthMissing));
        }
        let takes_token = offer == Offer::Basic && self.takes_token().await;
        let offer = match offer {
            Offer::Basic if takes_token => Offer::Token,
            offer => offer,
        };
        let (way, digest) = match offer {
            Offer::Digest(challenge) => {
                let session = DigestSession::new(challenge).map_err(fail)?;
                (SignIn::Digest, Some(session))
            }
            Offer::Token => (SignIn::OnvifToken, None),
            Offer::Basic => (SignIn::Basic, None),
            Offer::Unknown(offered) => return Err(fail(Fault::AuthMethod { offered })),
        };
        if let Some(before) = self.0.target.before.filter(|before| way < *before) {
            return Err(fail(Fault::AuthWeaker { before, now: way }));
        }
        let mut signing = self.signing();
        // Two questions may have asked at the same time.
        if signing.way == SignIn::None {
            signing.way = way;
            signing.digest = digest;
        }
        Ok(())
    }

    /// Basic goes over the network as it is, so the camera is asked for the token first.
    async fn takes_token(&self) -> bool {
        let question = device::service_capabilities();
        let asked = self
            .once(
                &question,
                Signature::default(),
                STEP_LIMIT,
                device::read_takes_token,
            )
            .await;
        matches!(asked, Ok(Verdict::Answer(true)))
    }

    /// After a refused signature: whether it makes sense to sign once more. A password that was
    /// refused is never tried again, because that could lock the account.
    async fn renew(&self, way: SignIn, offer: Offer) -> Result<bool, Failure> {
        match (way, offer) {
            (SignIn::Digest, Offer::Digest(challenge)) => {
                let mut signing = self.signing();
                // Not every camera says that its number is used up. Where the login was right
                // before, a refusal means that.
                if !challenge.is_stale() && !signing.proven {
                    return Ok(false);
                }
                signing.digest = Some(DigestSession::new(challenge).map_err(Failure::new)?);
                Ok(true)
            }
            (SignIn::OnvifToken, _) => {
                let before = self.signing().offset;
                let Some(offset) = self.read_offset().await? else {
                    return Ok(false);
                };
                self.signing().offset = offset;
                Ok(offset.abs_diff(before) > CLOCK_MOVED)
            }
            _ => Ok(false),
        }
    }

    fn refused(&self, question: &Question) -> Failure {
        let Some(login) = self.login() else {
            return Failure::new(Fault::AuthMissing);
        };
        let user = login.user.clone();
        Failure::new(if self.signing().proven {
            Fault::AuthRightMissing {
                user: Some(user),
                asked: question.name.to_owned(),
                right: Some(question.right.to_owned()),
            }
        } else {
            Fault::AuthWrongPassword { user }
        })
    }

    pub(crate) fn place(&self, question: &Question) -> Result<Place, Failure> {
        if let Some(reference) = &question.reference {
            return Ok(reference.place.clone());
        }
        let places = self.places();
        let named = match question.service {
            Service::Device => Some(Place {
                port: self.door().port,
                path: DEVICE_PATH.to_owned(),
            }),
            Service::Media1 => places.and_then(|places| places.media1.clone()),
            Service::Media2 => places.and_then(|places| places.media2.clone()),
            Service::Events => places.and_then(|places| places.events.clone()),
            Service::Other { namespace, .. } => places.and_then(|places| {
                let mut others = places.others.iter();
                Some(others.find(|(name, _)| name == namespace)?.1.clone())
            }),
        };
        named.ok_or_else(|| {
            Failure::new(match question.service.function() {
                Some(function) => Fault::FunctionMissing { function },
                None => Fault::Internal {
                    r#where: "the address of a service".to_owned(),
                },
            })
        })
    }

    /// Asks once, over a connection of its own.
    async fn once<T>(
        &self,
        question: &Question,
        signature: Signature,
        limit: Duration,
        read: Reader<T>,
    ) -> Result<Verdict<T>, Failure> {
        let place = self.place(question)?;
        let envelope = question.envelope(
            signature.security.as_deref(),
            &random().map_err(Failure::new)?,
        );
        let request = http::request(
            self.host(),
            &place,
            &question.action,
            signature.authorization.as_deref(),
            &envelope,
        );
        let started = Instant::now();
        let reply = http::post(
            self.host(),
            self.door(),
            &place,
            &request,
            question.name,
            limit,
        )
        .await;
        let status = reply.as_ref().map_or_else(
            |fault| fault.code().to_owned(),
            |reply| reply.status.to_string(),
        );
        bh_log::debug!(
            "{}: {} answered {status} after {} ms",
            self.host(),
            question.name,
            started.elapsed().as_millis()
        );
        let reply = reply.map_err(Failure::new)?;
        judge(&reply, question, self.login(), read)
    }
}

/// Our clock.
pub(crate) fn now() -> Result<UtcMicros, Failure> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_micros()).ok())
        .and_then(|micros| UtcMicros::new(micros).ok())
        .ok_or_else(|| {
            Failure::new(Fault::Internal {
                r#where: "the clock of the server".to_owned(),
            })
        })
}
