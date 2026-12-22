//! A stream that is ready or runs: the session of `bh-rtsp`, with key frames by ONVIF first.

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bh_driver::{
    Answer, CONNECT_LIMIT, Call, DriverError, Fault, KeyFrameWay, Login, Running, STEP_LIMIT,
    Session, SignIn, Sink, StartFacts, StartTimes, Step, StepState,
};
use bh_model::fingerprint::Fingerprint;
use bh_onvif::Camera;
use bh_rtsp::{Limits, RtspUrl, SECURE_PORT, Track, TrackKind};
use tokio::time::sleep;

use crate::errors::{error, within};

/// PLAY goes first; a key frame asked for before the stream runs may be lost.
const PLAY_FIRST: Duration = Duration::from_millis(100);

/// Where the stream is, as the camera said, and how to sign in there.
pub(crate) struct Asked {
    pub profile: String,
    /// Which of the streams at the address.
    pub kind: TrackKind,
    pub address: String,
    pub transport: bh_rtsp::Transport,
    pub name: String,
    pub login: Option<Login>,
    pub before: Option<SignIn>,
    /// Only for an encrypted transport: what the camera has to show.
    pub certificate: Option<Fingerprint>,
}

/// How a stream was signed in to, and the certificate it showed when it is encrypted.
pub(crate) type Shown = (SignIn, Option<Fingerprint>);

pub(crate) struct StreamSession {
    session: bh_rtsp::Session,
    camera: Camera,
    profile: String,
    name: String,
    times: StartTimes,
    /// The camera knows no key frame on request by ONVIF, so it is not asked again.
    only_rtcp: AtomicBool,
}

impl StreamSession {
    pub async fn prepare(
        call: Call<'_>,
        camera: &Camera,
        asked: Asked,
        sink: Arc<dyn Sink>,
    ) -> Result<(Self, Shown), DriverError> {
        let (address, secure_port) = plain(&asked.address);
        let url = RtspUrl::parse(&address).map_err(|why| {
            let fault = Fault::AnswerNotUnderstood {
                asked: "GetStreamUri".to_owned(),
                answer: why.to_string(),
            };
            DriverError::new(fault, Step::SetUp, call.at)
        })?;
        let is_secure = matches!(asked.transport, bh_rtsp::Transport::Secure { .. });
        let transport = if is_secure {
            // The port of an open address is that of the open service.
            let port = if secure_port { url.port() } else { SECURE_PORT };
            bh_rtsp::Transport::Secure { port }
        } else {
            asked.transport
        };
        let target = bh_rtsp::Target {
            url,
            login: asked.login,
            before: asked.before,
            transport,
            limits: Limits {
                connect: CONNECT_LIMIT.min(call.limit),
                answer: STEP_LIMIT.min(call.limit),
                silence: STEP_LIMIT,
            },
            at: call.at.clone(),
            stream: asked.name.clone(),
        };
        let described = if is_secure {
            bh_rtsp::connect_secure(target, asked.certificate.as_ref()).await?
        } else {
            bh_rtsp::connect(target).await?
        };
        let shown = (described.sign_in(), described.certificate().cloned());
        let track = match asked.kind {
            TrackKind::Video => described.video()?,
            kind => {
                let mut tracks = described.tracks().iter();
                let track: Option<&Track> = tracks.find(|track| track.kind == kind);
                track.cloned().ok_or_else(|| {
                    let fault = Fault::StreamProfileMissing {
                        profile: asked.name.clone(),
                        offered: Vec::new(),
                    };
                    DriverError::new(fault, Step::SetUp, call.at)
                })?
            }
        };
        let session = described.prepare(&track, sink).await?;
        let session = Self {
            session,
            camera: camera.clone(),
            profile: asked.profile,
            name: asked.name,
            times: StartTimes::default(),
            // Sound and metadata have no key frames to ask for.
            only_rtcp: AtomicBool::new(asked.kind != TrackKind::Video),
        };
        Ok((session, shown))
    }

    /// For the report of the step: the stream and how it comes.
    pub fn found(&self) -> Vec<(&'static str, String)> {
        let in_use = self.session.transport();
        vec![
            ("stream", self.name.clone()),
            ("transport", in_use.transport.named().to_string()),
        ]
    }
}

/// The address as `RtspUrl` reads it, and whether its port is one for encrypted RTSP.
fn plain(address: &str) -> (String, bool) {
    let Some(rest) = address.strip_prefix("rtsps://") else {
        return (address.to_owned(), false);
    };
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let port = if host.contains(':') {
        String::new()
    } else {
        format!(":{SECURE_PORT}")
    };
    (format!("rtsp://{host}{port}{path}"), true)
}

/// `false`: the camera answered, but does not do it.
async fn ask_by_onvif(
    camera: &Camera,
    profile: &str,
    only_rtcp: &AtomicBool,
    call: Call<'_>,
) -> Result<bool, DriverError> {
    if only_rtcp.load(Ordering::Relaxed) {
        return Ok(false);
    }
    match camera.key_frame(profile).await {
        Ok(()) => Ok(true),
        Err(failure)
            if failure.is_answer()
                || matches!(
                    failure.fault,
                    Fault::StreamKeyFrameUnsupported { .. } | Fault::AuthRightMissing { .. }
                ) =>
        {
            bh_log::debug!("{}: no key frame by ONVIF: {failure}", call.at.address);
            only_rtcp.store(true, Ordering::Relaxed);
            Ok(false)
        }
        Err(failure) => Err(error(failure, Step::InUse, call.at)),
    }
}

impl Session for StreamSession {
    /// The session asks by RTCP itself when the first picture is no key frame; ONVIF is asked
    /// beside it, and whichever the camera follows ends the wait.
    fn start<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, Running> {
        Box::pin(async move {
            call.report.step(Step::FirstFrame, StepState::Running);
            let (camera, profile, only_rtcp) = (&self.camera, &self.profile, &self.only_rtcp);
            let asking = async {
                sleep(PLAY_FIRST).await;
                if let Err(error) = ask_by_onvif(camera, profile, only_rtcp, call).await {
                    bh_log::debug!("no key frame was asked for: {error}");
                }
                std::future::pending::<Infallible>().await
            };
            let session = &mut self.session;
            let starting = async {
                tokio::select! {
                    started = session.start(call.limit) => started,
                    never = asking => match never {},
                }
            };
            let started = within(call, "PLAY", Step::FirstFrame, starting).await?;
            self.times.add(started.first_frame);
            let millis = started.first_frame.as_millis().to_string();
            // UDP that does not arrive shows only now, so the way is told again.
            let mut found = self.found();
            found.push(("milliseconds", millis));
            call.report.step(Step::FirstFrame, StepState::Done(found));
            let in_use = self.session.transport();
            Ok(Running {
                transport: in_use.transport.named(),
                changed: in_use.changed,
                config: started.config,
            })
        })
    }

    fn pause<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, ()> {
        Box::pin(within(call, "PAUSE", Step::InUse, self.session.pause()))
    }

    fn key_frame<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, KeyFrameWay> {
        let work = async move {
            if ask_by_onvif(&self.camera, &self.profile, &self.only_rtcp, call).await? {
                return Ok(KeyFrameWay::Onvif);
            }
            self.session.key_frame().await?;
            Ok(KeyFrameWay::Rtcp)
        };
        Box::pin(within(call, "a key frame", Step::InUse, work))
    }

    fn start_facts(&self) -> StartFacts {
        self.times.facts(self.session.start_way())
    }
}
