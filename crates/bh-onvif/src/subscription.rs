//! Listens to a camera: a subscription in the camera that we ask again and again.

use std::time::Duration;

use bh_driver::{EventKind, Fault};
use bh_media::UtcMicros;

use crate::camera::{Camera, now};
use crate::events::{self, Pulled};
use crate::fault::Failure;
use crate::read::nothing;
use crate::soap::Reference;
use crate::topics::{CameraEvent, KNOWN, best_motion, event};

/// How long the camera may keep a question waiting for an event.
const WAIT: Duration = Duration::from_secs(20);
/// Added to it for the answer itself.
const SPARE: Duration = Duration::from_secs(10);
/// With less than this left the subscription is prolonged, in microseconds.
const RENEW_BELOW: i64 = 30_000_000;
const END_LIMIT: Duration = Duration::from_secs(2);

/// Events of one camera. Dropping it leaves the subscription to end by itself within a minute;
/// [`Subscription::end`] frees its place at once.
#[derive(Debug)]
pub struct Subscription {
    camera: Camera,
    reference: Reference,
    /// Empty: all of them.
    kinds: Vec<EventKind>,
    /// The one topic of motion that counts. `None` until the first one came, when the camera
    /// did not list its topics.
    motion: Option<String>,
    missing: Vec<EventKind>,
    offered: Vec<String>,
    wait: Duration,
    /// When it ends, by the clock of the camera.
    until: Option<UtcMicros>,
    last_answer: UtcMicros,
}

impl Camera {
    /// Asks for events of these kinds; without any, for everything the camera reports. The
    /// first answers say how things stand now (`CameraEvent::present`).
    pub async fn subscribe(&self, kinds: &[EventKind]) -> Result<Subscription, Failure> {
        // Without the list everything is asked for, and what comes is sorted here.
        let listed = match self
            .ask(&events::properties(), events::read_properties)
            .await
        {
            Ok(listed) => Some(listed),
            Err(failure) if failure.is_answer() => None,
            Err(failure) => return Err(failure),
        };
        let motion = listed
            .as_ref()
            .and_then(|listed| best_motion(|path| listed.onvif.iter().any(|one| one == path)));
        let wants = |kind: &EventKind| kinds.is_empty() || kinds.contains(kind);
        let mut topics = Vec::new();
        let mut missing = Vec::new();
        if let Some(listed) = &listed {
            topics.extend(
                KNOWN
                    .iter()
                    .filter(|known| {
                        wants(&known.kind) && listed.onvif.iter().any(|one| one == known.path)
                    })
                    .filter(|known| known.kind != EventKind::Motion || motion == Some(known.path)),
            );
            missing.extend(
                [EventKind::Motion, EventKind::Tampering, EventKind::Input]
                    .into_iter()
                    .filter(|kind| wants(kind) && !topics.iter().any(|known| known.kind == *kind)),
            );
        }
        // A topic of a maker is only known by its text, so the camera cannot be asked for it.
        let open = kinds.is_empty() || kinds.iter().any(|kind| matches!(kind, EventKind::Other(_)));
        let filter: Vec<&str> = if open {
            Vec::new()
        } else {
            topics.iter().map(|known| known.path).collect()
        };
        let created = self.create(&filter).await?;
        let own_port = self.places().and_then(|places| places.own_port);
        let reference = events::reference(&created, self.door(), own_port).ok_or_else(|| {
            Failure::new(Fault::AnswerNotUnderstood {
                asked: "CreatePullPointSubscription".to_owned(),
                answer: "the address of the subscription is none".to_owned(),
            })
        })?;
        Ok(Subscription {
            camera: self.clone(),
            reference,
            kinds: kinds.to_vec(),
            motion: motion.map(str::to_owned),
            missing,
            offered: listed.map(|listed| listed.all).unwrap_or_default(),
            wait: WAIT,
            until: created.until,
            last_answer: now()?,
        })
    }

    async fn create(&self, filter: &[&str]) -> Result<events::Created, Failure> {
        let mut asked = self
            .ask(&events::create(filter), events::read_created)
            .await;
        if !filter.is_empty() && matches!(&asked, Err(failure) if failure.is_answer()) {
            asked = self.ask(&events::create(&[]), events::read_created).await;
        }
        asked.map_err(|mut failure| {
            // Cameras name this in many ways, so any fault here counts as "no place left".
            let is_missing = matches!(failure.fault, Fault::FunctionMissing { .. });
            if failure.soap.is_some() && !is_missing {
                let limit = self.places().and_then(|places| places.max_pull_points);
                failure.fault = Fault::EventsFull { limit };
            }
            failure
        })
    }
}

impl Subscription {
    /// Kinds that were asked for and that the camera does not have. Empty when it did not say
    /// what it has.
    pub fn missing(&self) -> &[EventKind] {
        &self.missing
    }

    /// Everything the camera says it can report, in its own words.
    pub fn offered(&self) -> &[String] {
        &self.offered
    }

    /// Waits for the next events, up to about 20 seconds; none in that time is an empty list.
    /// After an error the subscription is lost: a new one begins with how things stand then.
    pub async fn next(&mut self) -> Result<Vec<CameraEvent>, Failure> {
        let mut pulled = self.pull().await;
        if let Err(failure) = &pulled
            && let Some(longest) = failure.soap.as_ref().and_then(|soap| soap.max_timeout)
            && longest < self.wait
        {
            self.wait = longest.max(Duration::from_secs(1));
            pulled = self.pull().await;
        }
        let pulled = pulled.map_err(|failure| self.lost(failure))?;
        self.last_answer = now()?;
        self.stay_alive(&pulled).await;
        Ok(self.sort(&pulled))
    }

    /// Ends it in the camera, too.
    pub async fn end(self) -> Result<(), Failure> {
        let question = events::unsubscribe(&self.reference);
        self.camera.ask_within(&question, nothing, END_LIMIT).await
    }

    async fn pull(&self) -> Result<Pulled, Failure> {
        let question = events::pull(&self.reference, self.wait);
        let limit = self.wait.saturating_add(SPARE);
        self.camera
            .ask_within(&question, events::read_pulled, limit)
            .await
    }

    fn lost(&self, failure: Failure) -> Failure {
        if failure.is_about_login() {
            return failure;
        }
        let detail = format!("{failure}\n{}", failure.detail);
        Failure::new(Fault::EventsLost {
            since: Some(self.last_answer),
        })
        .with_detail(detail)
    }

    /// Each question prolongs the subscription. Only where a camera does not do that it is
    /// asked to; one that does not know the call either ends it, and that shows by itself.
    async fn stay_alive(&mut self, pulled: &Pulled) {
        let (Some(now), Some(until)) = (pulled.now, pulled.until) else {
            return;
        };
        let moved = self.until.is_none_or(|before| until > before);
        self.until = Some(until);
        if moved || until.get().saturating_sub(now.get()) >= RENEW_BELOW {
            return;
        }
        let question = events::renew(&self.reference);
        match self.camera.ask(&question, events::read_renewed).await {
            Ok(until) => self.until = until.or(self.until),
            Err(failure) => bh_log::debug!(
                "{}: the events were not prolonged: {failure}",
                self.camera.host()
            ),
        }
    }

    fn sort(&mut self, pulled: &Pulled) -> Vec<CameraEvent> {
        let notices = &pulled.notices;
        if self.motion.is_none() {
            self.motion = best_motion(|path| {
                notices
                    .iter()
                    .any(|notice| notice.path.as_deref() == Some(path))
            })
            .map(str::to_owned);
        }
        notices
            .iter()
            .map(|notice| (event(notice), &notice.path))
            .filter(|(event, path)| match event.kind {
                EventKind::Motion => **path == self.motion,
                _ => true,
            })
            .map(|(event, _)| event)
            .filter(|event| self.kinds.is_empty() || self.kinds.contains(&event.kind))
            .collect()
    }
}
