//! Recordings of one track: the picture of a moment, and playing from one in both directions.

use std::time::{Duration, Instant};

use bh_archive::{ArchiveError, Direction, Found, GapReason, PartKind, Recorded};
use bh_media::{Flags, StartPoint, UtcMicros};

use super::beside::{Part, recorded_parts};
use super::choice::choose;
use super::message::{Frames, Gap, Say};
use super::out::{Ended, Out, Picture};
use super::shelf::{Hole, Next, Outcome, Shelf, end_of, just_before, on_disk};
use super::stamp::{down, iso, up};
use super::strip::Strips;
use super::track::{Credit, Work};

/// After it new streams and storages are looked for.
const FRESH: Duration = Duration::from_secs(30);
/// A smaller hole is only an estimate of how long the last picture was shown.
pub(super) const HOLE: i64 = 1_000_000;
/// A picture of a moment comes with the metadata of so much before it.
const AROUND: i64 = 1_000_000;

/// The readers of a track. They keep their place and their open file from one request to the
/// next, which makes a jump near the last one fast.
#[derive(Default)]
pub(super) struct Place(Option<Opened>);

struct Opened {
    shelf: Shelf,
    /// What is recorded beside the video.
    parts: Vec<Part>,
    since: Instant,
}

#[derive(Clone, Copy)]
pub(super) struct Asked {
    pub(super) req: u32,
    pub(super) from: UtcMicros,
    pub(super) frames: Frames,
}

impl Place {
    async fn with<T: Send + 'static>(
        &mut self,
        work: &Work,
        act: impl FnOnce(&mut Shelf) -> Result<T, ArchiveError> + Send + 'static,
    ) -> Result<T, Ended> {
        let known = self.0.take();
        let (cameras, sensor) = (work.cameras.clone(), work.sensor.clone());
        let preferred = cameras.camera(&sensor).and_then(|camera| {
            let uses = &camera.sensor.uses;
            let stream = choose(work.wanted, work.width, uses, &camera.streams)?;
            Some(stream.id.as_str().to_owned())
        });
        let done = on_disk(move || {
            let mut opened = known.unwrap_or_else(|| Opened {
                shelf: Shelf::open(&*cameras, &sensor, preferred.as_deref()),
                parts: recorded_parts(&*cameras, &sensor),
                since: Instant::now(),
            });
            let done = act(&mut opened.shelf)?;
            Ok((done, opened))
        });
        let (done, opened) = done.await?;
        self.0 = Some(opened);
        Ok(done)
    }

    /// Before a new request, never in the middle of one.
    fn refresh(&mut self) {
        self.0 = self
            .0
            .take()
            .filter(|opened| opened.since.elapsed() < FRESH);
    }

    /// Says which parts are recorded, unless the viewer knows it.
    async fn tell_parts(&self, work: &mut Work) -> Result<(), Ended> {
        let parts = self.0.as_ref().map(|opened| &opened.parts);
        let Some(parts) = parts.filter(|parts| work.parts_told.as_ref() != Some(*parts)) else {
            return Ok(());
        };
        let track = work.out.track;
        let parts = parts.clone();
        work.parts_told = Some(parts.clone());
        say(work, Say::Parts { track, parts }).await
    }
}

pub(super) async fn goto(
    work: &mut Work,
    place: &mut Place,
    req: u32,
    at: UtcMicros,
    frames: Frames,
) -> Result<(), Ended> {
    place.refresh();
    let found = place.with(work, move |shelf| shelf.seek(at)).await?;
    place.tell_parts(work).await?;
    let start = match found {
        Found::At(start) => start,
        found => {
            let hole = found.hole().unwrap_or_default();
            return say_gap(work, req, hole, None).await;
        }
    };
    if work.is_over() {
        return Err(Ended::Over);
    }
    if frames == Frames::Key {
        let Some(frame) = place.with(work, Shelf::key_frame).await? else {
            return say_gap(work, req, Hole::default(), None).await;
        };
        say_found(work, req, start, end_of(&frame), 1).await?;
        let flags = Flags {
            last_of_answer: true,
            ..flags(&frame, None)
        };
        return send(work, req, &frame, flags, None).await;
    }
    let is_over = work.over();
    let survey = move |shelf: &mut Shelf| {
        let survey = shelf.survey(start, at)?;
        // While somebody drags along the timeline most jumps end here.
        if !is_over() {
            shelf.again(start)?;
        }
        Ok(survey)
    };
    let survey = place.with(work, survey).await?;
    if work.is_over() {
        return Err(Ended::Over);
    }
    say_found(work, req, start, survey.end, survey.frames).await?;
    // Sound says nothing beside a picture that stands still.
    let around = survey.wanted.get().saturating_sub(AROUND);
    let around = UtcMicros::new(around).map_or(start, |around| around.max(start));
    let mut strips = Strips::new(work, req, around, &[PartKind::Metadata]);
    let mut sent = 0;
    while sent < survey.frames {
        let is_first = sent == 0;
        let (batch, is_end) = place
            .with(work, move |shelf| shelf.batch(true, is_first))
            .await?;
        for frame in &batch {
            // The rest of the group is not needed.
            if sent == survey.frames {
                break;
            }
            sent += 1;
            strips.until(work, frame.time, false, None).await?;
            let flags = Flags {
                last_of_answer: sent == survey.frames,
                ..flags(frame, Some(survey.wanted))
            };
            send(work, req, frame, flags, None).await?;
        }
        if is_end && sent < survey.frames {
            // Deleted since it was counted.
            return end(work, req).await;
        }
    }
    Ok(())
}

pub(super) async fn forward(
    work: &mut Work,
    place: &mut Place,
    asked: Asked,
    credit: &Credit,
) -> Result<(), Ended> {
    let req = asked.req;
    let Some(start) = begin(work, place, asked, Direction::Forward).await? else {
        return end(work, req).await;
    };
    if asked.frames == Frames::Key {
        return starts(work, place, asked, (Direction::Forward, start), credit).await;
    }
    let kinds = [PartKind::Sound, PartKind::Metadata];
    // In a gap the video begins behind it, and so does the rest.
    let mut strips = Strips::new(work, req, asked.from.max(start), &kinds);
    let mut shown_to = start.get();
    let mut is_after_hole = false;
    loop {
        let (batch, is_end) = place.with(work, |shelf| shelf.batch(false, true)).await?;
        for frame in &batch {
            let from = UtcMicros::new(shown_to).unwrap_or(start);
            if frame.gap_before.is_some() && frame.time > from {
                let hole = (frame.gap_before, Some(from), Some(frame.time));
                say_gap(work, req, hole, Some(frame.time)).await?;
            }
            let mut flags = flags(frame, Some(asked.from));
            flags.gap_before |= std::mem::take(&mut is_after_hole);
            let strips = strips.until(work, frame.time, flags.gap_before, Some(credit));
            strips.await?;
            send(work, req, frame, flags, Some(credit)).await?;
            shown_to = shown_to.max(end_of(frame));
        }
        if !is_end {
            continue;
        }
        let last = UtcMicros::new(shown_to).unwrap_or(start);
        let turn = move |shelf: &mut Shelf| shelf.turn(Direction::Forward, last);
        let Some(next) = place.with(work, turn).await? else {
            return end(work, req).await;
        };
        if next.get().saturating_sub(shown_to) > HOLE {
            is_after_hole = true;
            say_gap(work, req, (None, Some(last), Some(next)), Some(next)).await?;
        }
    }
}

/// Whole groups, the newest first, each in the order of decoding.
pub(super) async fn backward(
    work: &mut Work,
    place: &mut Place,
    asked: Asked,
    credit: &Credit,
) -> Result<(), Ended> {
    let Some(mut start) = begin(work, place, asked, Direction::Back).await? else {
        return end(work, asked.req).await;
    };
    if asked.frames == Frames::Key {
        return starts(work, place, asked, (Direction::Back, start), credit).await;
    }
    loop {
        let (mut is_first, mut is_over) = (true, false);
        while !is_over {
            let read = move |shelf: &mut Shelf| shelf.batch(true, is_first);
            let (batch, is_end) = place.with(work, read).await?;
            for frame in &batch {
                send(work, asked.req, frame, flags(frame, None), Some(credit)).await?;
            }
            (is_first, is_over) = (false, is_end);
        }
        let earlier = move |shelf: &mut Shelf| shelf.earlier(start);
        match place.with(work, earlier).await? {
            Some(next) => start = go(work, asked.req, next).await?,
            None => return end(work, asked.req).await,
        }
    }
}

/// Start points alone, which is enough for playing very fast.
async fn starts(
    work: &mut Work,
    place: &mut Place,
    asked: Asked,
    (direction, mut start): (Direction, UtcMicros),
    credit: &Credit,
) -> Result<(), Ended> {
    loop {
        if let Some(frame) = place.with(work, Shelf::key_frame).await? {
            send(work, asked.req, &frame, flags(&frame, None), Some(credit)).await?;
        }
        let step = move |shelf: &mut Shelf| match direction {
            Direction::Forward => shelf.later(start),
            Direction::Back => shelf.earlier(start),
        };
        match place.with(work, step).await? {
            Some(next) => start = go(work, asked.req, next).await?,
            None => return end(work, asked.req).await,
        }
    }
}

/// The start point to play from. In a gap it is the next one in the direction.
async fn begin(
    work: &mut Work,
    place: &mut Place,
    asked: Asked,
    direction: Direction,
) -> Result<Option<UtcMicros>, Ended> {
    place.refresh();
    let find = move |shelf: &mut Shelf| {
        let found = shelf.seek(asked.from)?;
        let near = match found {
            Found::At(start) => return Ok(Some((start, None))),
            Found::Gap { after, .. } if direction == Direction::Forward => after,
            Found::Gap { before, .. } => before.and_then(just_before),
        };
        let start = match near {
            Some(near) => shelf.seek(near)?.start(),
            None => None,
        };
        Ok(start.map(|start| (start, found.hole())))
    };
    let next = place.with(work, find).await?;
    place.tell_parts(work).await?;
    match next {
        Some(next) => go(work, asked.req, next).await.map(Some),
        None => Ok(None),
    }
}

async fn go(work: &Work, req: u32, (start, hole): Next) -> Result<UtcMicros, Ended> {
    if let Some(hole) = hole {
        say_gap(work, req, hole, Some(start)).await?;
    }
    Ok(start)
}

fn flags(frame: &Recorded, wanted: Option<UtcMicros>) -> Flags {
    Flags {
        start_point: frame.start != StartPoint::No,
        decode_only: wanted.is_some_and(|wanted| frame.time < wanted),
        gap_before: frame.gap_before.is_some(),
        loss_before: frame.loss_before,
        ..Flags::default()
    }
}

/// Another request ends the waiting, for credit as well as for the line.
async fn send(
    work: &mut Work,
    request: u32,
    frame: &Recorded,
    flags: Flags,
    credit: Option<&Credit>,
) -> Result<(), Ended> {
    let next = work.next_order();
    let picture = Picture {
        request,
        flags,
        time: frame.time,
        duration_micros: frame.duration_micros,
        config: &frame.config,
        data: &frame.data,
    };
    paced(next, &mut work.out, picture, credit).await
}

/// Sends a frame once there is credit for it, unless `next` comes first.
pub(super) async fn paced(
    next: impl Future<Output = ()>,
    out: &mut Out,
    picture: Picture<'_>,
    credit: Option<&Credit>,
) -> Result<(), Ended> {
    let sending = async {
        if let Some(credit) = credit {
            credit.wait().await;
            credit.spend(picture.data.len());
        }
        out.picture(picture).await
    };
    tokio::select! {
        biased;
        () = next => Err(Ended::Over),
        sent = sending => sent,
    }
}

async fn say(work: &Work, say: Say) -> Result<(), Ended> {
    tokio::select! {
        biased;
        () = work.next_order() => Err(Ended::Over),
        said = work.out.say(say) => said,
    }
}

async fn end(work: &Work, req: u32) -> Result<(), Ended> {
    let track = work.out.track;
    say(work, Say::End { track, req }).await
}

async fn say_found(
    work: &Work,
    req: u32,
    start: UtcMicros,
    end: i64,
    frames: u32,
) -> Result<(), Ended> {
    let position = Say::Position {
        track: work.out.track,
        req,
        from: iso(up(start.get())),
        to: iso(down(end)),
        before: None,
        after: None,
        gap: None,
        frames,
    };
    say(work, position).await
}

/// `next`: where playing goes on.
async fn say_gap(
    work: &Work,
    req: u32,
    (reason, before, after): Hole,
    next: Option<UtcMicros>,
) -> Result<(), Ended> {
    let before = before.and_then(|time| iso(down(time.get())));
    let after = after.and_then(|time| iso(up(time.get())));
    let is_known = reason.is_some() || after.is_some();
    let gap = is_known.then(|| Gap {
        reason: reason.map(GapReason::as_str),
        from: before.clone(),
        to: after.clone(),
    });
    let position = Say::Position {
        track: work.out.track,
        req,
        from: next.and_then(|time| iso(up(time.get()))),
        to: None,
        before,
        after,
        gap,
        frames: 0,
    };
    say(work, position).await
}
