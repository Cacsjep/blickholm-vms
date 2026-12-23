//! What a person wishes of our own streams, brought to a device that is connected: once for each
//! change. Afterwards the device is asked what it sends now, and the management server is told.
//! A stream that was in the camera before is never touched, whatever its wish says.

use bh_driver::{
    Again, Call, Changed, DriverError, Fault, Report, SettingValue, Settings, Step, StepState,
};
use bh_media::Codec as Media;
use bh_model::error::ApiError;
use bh_model::id::DeviceId;
use bh_model::stream::{Codec, Profile, Stream, StreamKind, StreamWish};

use super::device::{LIMIT, Reached};
use super::{Cameras, lock, parts, seen};
use crate::config::{Seen, World};

/// In a notice: the id of the stream it is about.
const STREAM: &str = "stream_id";

const RATE: &str = "stream.rate";
const GOP: &str = "stream.gop";

/// The device stays connected meanwhile, so its line does not show these steps.
pub(crate) struct Quiet;

impl Report for Quiet {
    fn step(&self, _: Step, _: StepState) {}
}

/// Brings what the device has not been told yet. `false`: it could not be asked, so this has to
/// be tried again.
pub(super) async fn settle(cameras: &Cameras, id: &DeviceId, reached: &mut Reached) -> bool {
    let (open, mut notices, of_parts) = {
        let world = lock(&cameras.0.world);
        let lines = lock(&cameras.0.lines);
        let known = |stream: &str| lines.wishes.get(stream).copied().unwrap_or_default();
        let (open, settled): (Vec<Stream>, Vec<Stream>) =
            ours(&world, id).partition(|one| known(one.id.as_str()) != one.wish);
        let of_parts = parts::notices(&world, id, &reached.sessions);
        (open, still_true(&reached.notices, &settled), of_parts)
    };
    let mut is_done = true;
    let at = reached.at.clone();
    let call = Call {
        at: &at,
        limit: LIMIT,
        report: &Quiet,
    };
    // The semaphore is never closed.
    let _turn = match (open.is_empty(), reached.is_untold) {
        (true, false) => None,
        _ => cameras.0.turns.acquire().await.ok(),
    };
    for stream in &open {
        let mut said = Vec::new();
        let mut is_told = true;
        if stream.wish != StreamWish::default()
            && let Some(settings) = reached.connected.device.settings()
        {
            let outcome = bring(call, settings, stream).await;
            reached.is_untold |= outcome.is_changed;
            if outcome.restarts {
                let fault = Fault::StreamEnded {
                    stream: stream.name.as_str().to_owned(),
                    reason: Some("its settings were changed".to_owned()),
                };
                let why = DriverError::new(fault, Step::InUse, &at);
                reached.sessions.end(stream.key.as_str(), why);
            }
            (said, is_told) = (outcome.notices, outcome.is_told);
        }
        for why in said {
            let why = of_stream(why, stream);
            bh_log::warn!("{}", why.error);
            notices.push(why);
        }
        is_done &= is_told;
        if is_told {
            let mut lines = lock(&cameras.0.lines);
            lines
                .wishes
                .insert(stream.id.as_str().to_owned(), stream.wish);
        }
    }
    notices.extend(of_parts);
    reached.is_untold |= notices != reached.notices;
    reached.notices = notices;
    if !reached.is_untold {
        return is_done;
    }
    match reached.connected.device.describe(call).await {
        Ok(description) => {
            let found = Seen {
                notices: reached.notices.clone(),
                ..seen::seen(id, &reached.connected, description)
            };
            cameras.outbox().seen(found);
            reached.is_untold = false;
            is_done
        }
        Err(why) => {
            bh_log::warn!("{why}");
            false
        }
    }
}

/// The notice with the stream it is about.
pub(super) fn of_stream(why: ApiError, stream: &Stream) -> ApiError {
    let why = why.with(STREAM, stream.id.as_str());
    // Some faults have a name of their own, which their sentence needs.
    if why.values.contains_key("name") {
        return why;
    }
    why.with("name", stream.name.as_str())
}

/// Only video has wishes.
fn ours(world: &World, device: &DeviceId) -> impl Iterator<Item = Stream> {
    let is_below = move |stream: &Stream| {
        let sensor = world.sensors.get(stream.sensor.as_str());
        sensor.is_some_and(|sensor| sensor.device == *device)
    };
    let all = world.streams.values();
    all.filter(|one| one.kind == StreamKind::Video && one.profile == Profile::Ours)
        .filter(move |one| is_below(one))
        .cloned()
}

/// Without the notices of wishes that are gone or are brought anew now, and of parts, which are
/// said anew each time.
fn still_true(notices: &[ApiError], settled: &[Stream]) -> Vec<ApiError> {
    let is_true = |notice: &&ApiError| {
        notice.values.get(STREAM).is_none_or(|id| {
            let mut settled = settled.iter();
            settled.any(|one| one.id.as_str() == id && one.wish != StreamWish::default())
        })
    };
    notices.iter().filter(is_true).cloned().collect()
}

struct Outcome {
    is_changed: bool,
    restarts: bool,
    /// Not when the device could not be asked and may answer later.
    is_told: bool,
    notices: Vec<ApiError>,
}

async fn bring(call: Call<'_>, settings: &dyn Settings, stream: &Stream) -> Outcome {
    let mut outcome = Outcome {
        is_changed: false,
        restarts: false,
        is_told: true,
        notices: Vec::new(),
    };
    // What was changed before the device went away still counts.
    if let Err(why) = send_all(call, settings, stream, &mut outcome).await {
        outcome.is_told = !is_worth_a_try(&why);
        outcome.notices.push(why.api_error());
    }
    outcome
}

/// The distance of key frames counts pictures, so where nobody chose it, it follows the rate the
/// device really has afterwards, for one key frame each second.
async fn send_all(
    call: Call<'_>,
    settings: &dyn Settings,
    stream: &Stream,
    outcome: &mut Outcome,
) -> Result<(), DriverError> {
    let taken = send(call, settings, stream, &changes(&stream.wish), outcome).await?;
    if stream.wish.rate.is_none() || stream.wish.gop.is_some() {
        return Ok(());
    }
    let rate = match taken {
        Some(rate) => Some(rate),
        // It was refused, so the one from before stays.
        None => {
            let now = settings.read(call, Some(stream.key.as_str())).await?;
            let rate = now.into_iter().find(|one| one.key == RATE);
            rate.map(|one| one.value)
        }
    };
    if let Some(SettingValue::Decimal(rate)) = rate
        && rate.is_finite()
    {
        let gop = SettingValue::Whole(rate.round().max(1.0) as i64);
        send(call, settings, stream, &[(GOP.to_owned(), gop)], outcome).await?;
    }
    Ok(())
}

/// The driver sends only what differs from what the device has. Gives back the rate the device
/// took, if it was asked for one and took any.
async fn send(
    call: Call<'_>,
    settings: &dyn Settings,
    stream: &Stream,
    changes: &[(String, SettingValue)],
    outcome: &mut Outcome,
) -> Result<Option<SettingValue>, DriverError> {
    let mut rate = None;
    let answers = settings.change(call, Some(stream.key.as_str()), changes);
    for ((setting, asked), answer) in changes.iter().zip(answers.await?) {
        let (got, restarts) = match answer {
            Changed::Done { restarts } => (asked.clone(), restarts),
            Changed::DoneOther { got, restarts, .. } => {
                let notice = took_other(stream, setting, &shown(asked), &shown(&got));
                outcome.notices.push(notice);
                (got, restarts)
            }
            Changed::Failed(why) => {
                outcome.notices.push(why.api_error());
                continue;
            }
        };
        outcome.is_changed = true;
        outcome.restarts |= restarts;
        if setting == RATE {
            rate = Some(got);
        }
    }
    Ok(rate)
}

fn took_other(stream: &Stream, setting: &str, asked: &str, got: &str) -> ApiError {
    let name = stream.name.as_str();
    let sentence = format!(
        "The camera took {got} instead of {asked} for {setting} of the stream {name}, because it \
         changes what does not suit it: choose another value if this one is not right."
    );
    ApiError::new("camera.took_other", sentence)
        .with("name", name)
        .with("setting", setting)
        .with("asked", asked)
        .with("got", got)
}

fn shown(value: &SettingValue) -> String {
    match value {
        SettingValue::Switch(true) => "on".to_owned(),
        SettingValue::Switch(false) => "off".to_owned(),
        SettingValue::Whole(number) => number.to_string(),
        SettingValue::Decimal(number) => number.to_string(),
        SettingValue::Text(text) => text.clone(),
    }
}

/// Not after a refused login: more tries may lock the account.
fn is_worth_a_try(why: &DriverError) -> bool {
    !matches!(
        why.fault().again(),
        Again::No | Again::Careful | Again::AfterLock
    )
}

/// By the names all drivers give these settings. What is automatic is left out, so it stays as
/// it is.
fn changes(wish: &StreamWish) -> Vec<(String, SettingValue)> {
    let codec = wish.codec.map(|codec| match codec {
        Codec::H264 => Media::H264,
        Codec::H265 => Media::H265,
        Codec::Av1 => Media::Av1,
        Codec::Mjpeg => Media::Mjpeg,
        Codec::Aac => Media::Aac,
        Codec::Opus => Media::Opus,
        Codec::G711A => Media::G711A,
        Codec::G711U => Media::G711U,
        Codec::OnvifMetadata => Media::OnvifMetadata,
    });
    let size = wish.size.map(|size| (size.width.get(), size.height.get()));
    let whole = |number: u32| SettingValue::Whole(number.into());
    let wished = [
        (
            "stream.codec",
            codec.map(|codec| SettingValue::Text(codec.to_string())),
        ),
        (
            "stream.size",
            size.map(|(width, height)| SettingValue::Text(format!("{width}x{height}"))),
        ),
        (
            RATE,
            wish.rate.map(|rate| SettingValue::Decimal(rate.into())),
        ),
        (GOP, wish.gop.map(whole)),
        ("stream.bitrate", wish.kilobits.map(whole)),
    ];
    let wished = wished.into_iter();
    wished
        .filter_map(|(key, value)| Some((key.to_owned(), value?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use bh_driver::At;
    use bh_model::number::Pixels;
    use bh_model::stream::PictureSize;

    use super::*;
    use crate::testing::{Fake, LARGE, handed, puts};

    #[test]
    fn a_wish_is_said_in_the_words_of_the_drivers() {
        assert!(changes(&StreamWish::default()).is_empty());
        let side = |pixels| Pixels::new(pixels).unwrap();
        let wish = StreamWish {
            codec: Some(Codec::H265),
            size: Some(PictureSize {
                width: side(1280),
                height: side(720),
            }),
            rate: Some(12.5),
            kilobits: Some(2_000),
            gop: Some(25),
        };
        let expected = [
            ("stream.codec", SettingValue::Text("H.265".to_owned())),
            ("stream.size", SettingValue::Text("1280x720".to_owned())),
            ("stream.rate", SettingValue::Decimal(12.5)),
            ("stream.gop", SettingValue::Whole(25)),
            ("stream.bitrate", SettingValue::Whole(2_000)),
        ];
        let expected = expected.map(|(key, value)| (key.to_owned(), value));
        assert_eq!(changes(&wish), expected);
    }

    /// What the device is told, and the codes of the notices.
    async fn told(rate: f32, gop: Option<u32>) -> (Vec<(String, SettingValue)>, Vec<String>) {
        let mut world = World::default();
        world.take(handed(1, true, puts()));
        let mut stream = world.streams[LARGE].clone();
        (stream.wish.rate, stream.wish.gop) = (Some(rate), gop);
        let at = At {
            server: "REC-01".to_owned(),
            driver: "fake".to_owned(),
            address: "192.0.2.20".to_owned(),
            device: None,
            log: String::new(),
        };
        let call = Call {
            at: &at,
            limit: LIMIT,
            report: &Quiet,
        };
        let fake = Fake::default();
        let outcome = bring(call, &fake, &stream).await;
        assert!(outcome.is_told && outcome.is_changed);
        let told = fake.told.lock().unwrap().concat();
        let codes = outcome.notices.into_iter().map(|one| one.code);
        (told, codes.collect())
    }

    #[tokio::test]
    async fn the_key_frames_follow_the_rate_the_camera_has() {
        let refused = "driver.setting.out_of_range";
        for (rate, chosen, gop, codes) in [
            (12.5, None, 13, vec![]),
            // It takes 10 instead, and with the refused 15 it stays at 25.
            (11.0, None, 10, vec!["camera.took_other"]),
            (15.0, None, 25, vec![refused]),
            (15.0, Some(50), 50, vec![refused]),
        ] {
            let (told, said) = told(rate, chosen).await;
            let expected = [
                (RATE.to_owned(), SettingValue::Decimal(rate.into())),
                (GOP.to_owned(), SettingValue::Whole(gop)),
            ];
            assert_eq!(told, expected);
            assert_eq!(said, codes);
        }
    }
}
