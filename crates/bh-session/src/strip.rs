//! Recorded sound and metadata of one track, sent in step with its video: each frame goes out
//! before the first picture that is not shown before it. They spend the same credit, so a slow
//! viewer gets both later and loses neither.

use std::collections::VecDeque;

use bh_archive::{ArchiveError, Direction, Found, PartKind, Recorded};
use bh_media::{Flags, UtcMicros};
use bh_model::error::ApiError;

use super::archive::{HOLE, paced};
use super::beside::On;
use super::out::{Ended, Out, Picture};
use super::shelf::{Shelf, on_disk};
use super::track::{Credit, Work};

/// So much is read ahead of the video.
const AHEAD: i64 = 2_000_000;
/// Where nothing is recorded, it is looked for again after so much of the video.
const PAUSE: i64 = 1_000_000;

/// The parts of one request.
pub(super) struct Strips {
    req: u32,
    all: Vec<Strip>,
    /// Nothing from before it is sent.
    start: UtcMicros,
    /// The time of the video, once it is past `start`.
    now: Option<UtcMicros>,
}

struct Strip {
    kind: PartKind,
    out: Out,
    on: Option<On>,
    /// Opened when the part is wanted.
    shelf: Option<Shelf>,
    ready: VecDeque<Recorded>,
    place: Place,
    /// The time of the video at which more is read.
    again: i64,
    /// Said once; the video goes on.
    is_broken: bool,
}

#[derive(Debug, Clone, Copy)]
struct Place {
    /// What was shown before is not wanted.
    from: UtcMicros,
    /// The reader is there.
    is_found: bool,
}

impl Strips {
    pub(super) fn new(work: &Work, req: u32, start: UtcMicros, kinds: &[PartKind]) -> Self {
        let strip = |kind: &PartKind| Strip {
            kind: *kind,
            out: work.out.beside(*kind),
            on: None,
            shelf: None,
            ready: VecDeque::new(),
            place: Place::at(start),
            again: i64::MIN,
            is_broken: false,
        };
        Self {
            req,
            all: kinds.iter().map(strip).collect(),
            start,
            now: None,
        }
    }

    /// Sends what belongs before the picture shown at `time`. `is_jump`: something is missing in
    /// the video before it, and is left out here, too.
    pub(super) async fn until(
        &mut self,
        work: &Work,
        time: UtcMicros,
        is_jump: bool,
        credit: Option<&Credit>,
    ) -> Result<(), Ended> {
        let begins = self.now.is_none();
        let now = match self.now {
            None if time < self.start => return Ok(()),
            None => time,
            Some(last) if is_jump || last.get().saturating_sub(time.get()) > HOLE => {
                self.start = time;
                for strip in &mut self.all {
                    strip.go(time);
                }
                time
            }
            // Pictures come in the order of decoding, which is not quite that of showing.
            Some(last) => last.max(time),
        };
        self.now = Some(now);
        for strip in &mut self.all {
            let on = work.beside.on(strip.kind);
            if on != strip.on {
                strip.on = on;
                // What the page showed when it was switched on counts only within this request.
                let shown = on.and_then(|on| on.from).unwrap_or(now);
                let from = if begins { self.start } else { shown };
                strip.go(from.max(self.start).min(now));
            }
            if on.is_some() && !strip.is_broken {
                strip.until(work, self.req, now, credit).await?;
            }
        }
        Ok(())
    }
}

impl Place {
    fn at(from: UtcMicros) -> Self {
        Self {
            from,
            is_found: false,
        }
    }
}

impl Strip {
    fn go(&mut self, from: UtcMicros) {
        self.ready.clear();
        self.place = Place::at(from);
        self.again = i64::MIN;
    }

    async fn until(
        &mut self,
        work: &Work,
        req: u32,
        now: UtcMicros,
        credit: Option<&Credit>,
    ) -> Result<(), Ended> {
        loop {
            while self.ready.front().is_some_and(|frame| frame.time <= now)
                && let Some(frame) = self.ready.pop_front()
            {
                match self.send(work, req, &frame, credit).await {
                    Err(Ended::Failed(why)) => return self.fail(work, req, why).await,
                    sent => sent?,
                }
            }
            if !self.ready.is_empty() || self.again > now.get() {
                return Ok(());
            }
            if let Err(why) = self.fill(work, now).await {
                return self.fail(work, req, why).await;
            }
        }
    }

    async fn send(
        &mut self,
        work: &Work,
        request: u32,
        frame: &Recorded,
        credit: Option<&Credit>,
    ) -> Result<(), Ended> {
        let flags = Flags {
            start_point: true,
            gap_before: frame.gap_before.is_some(),
            loss_before: frame.loss_before,
            ..Flags::default()
        };
        let picture = Picture {
            request,
            flags,
            time: frame.time,
            duration_micros: frame.duration_micros,
            config: &frame.config,
            data: &frame.data,
        };
        paced(work.next_order(), &mut self.out, picture, credit).await
    }

    /// The video goes on without it.
    async fn fail(&mut self, work: &Work, req: u32, why: ApiError) -> Result<(), Ended> {
        self.is_broken = true;
        self.ready.clear();
        bh_log::warn!("{}", why.error);
        tokio::select! {
            biased;
            () = work.next_order() => Err(Ended::Over),
            said = self.out.error(req, why) => said,
        }
    }

    /// Reads on, or says when to look again.
    async fn fill(&mut self, work: &Work, now: UtcMicros) -> Result<(), ApiError> {
        let (cameras, sensor, kind) = (work.cameras.clone(), work.sensor.clone(), self.kind);
        let (known, place) = (self.shelf.take(), self.place);
        let read = on_disk(move || {
            let open = || Shelf::of_part(&*cameras, &sensor, kind);
            let mut shelf = known.unwrap_or_else(open);
            let read = read(&mut shelf, place, now)?;
            Ok((shelf, read))
        });
        let (shelf, read) = read.await?;
        self.shelf = Some(shelf);
        self.place = read.place;
        self.again = read.again;
        self.ready.extend(read.frames);
        Ok(())
    }
}

struct Read {
    /// None: nothing is there now, and `again` is later.
    frames: Vec<Recorded>,
    place: Place,
    again: i64,
}

fn read(shelf: &mut Shelf, mut place: Place, now: UtcMicros) -> Result<Read, ArchiveError> {
    let mut again = now.get().saturating_add(PAUSE);
    if !place.is_found {
        match shelf.seek(place.from)? {
            Found::At(_) => place.is_found = true,
            Found::Gap {
                after: Some(after), ..
            } => {
                place.from = after;
                if after <= now {
                    place.is_found = matches!(shelf.seek(after)?, Found::At(_));
                } else {
                    again = after.get();
                }
            }
            Found::Gap { .. } => {}
        }
    }
    let mut frames = Vec::new();
    if place.is_found {
        let until = now.get().saturating_add(AHEAD);
        frames = shelf.stretch(place.from, until)?;
        match frames.last() {
            Some(last) => {
                let behind = last.time.get().saturating_add(1);
                place.from = UtcMicros::new(behind).unwrap_or(last.time);
                // More may follow that is due already.
                again = now.get();
            }
            // Nothing follows here yet; another reader may have it.
            None => {
                shelf.turn(Direction::Forward, place.from)?;
            }
        }
    }
    Ok(Read {
        frames,
        place,
        again,
    })
}
