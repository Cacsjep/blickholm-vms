//! What a person sets of a stream: the wishes for its picture, and how it travels.

use std::sync::Arc;

use bh_action::{Done, Order};
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::device::Device;
use bh_model::error::ApiError;
use bh_model::id::StreamId;
use bh_model::number::Pixels;
use bh_model::stream::{Codec, PictureSize, Profile, Stream, StreamWish};
use serde::Deserialize;
use serde_json::json;

use super::{device_of, gone, home, whole};
use crate::config::{Config, Password};
use crate::settings;

const AUTOMATIC: &str = "automatic";

pub const STREAM_SET: Action = Action {
    name: "stream.set",
    sentence: "Changes what a stream of a camera should look like and how it travels. What is \
               not named stays.",
    inputs: &[
        Input::optional(
            "codec",
            Type::Choice(&[AUTOMATIC, "h264", "h265", "av1", "mjpeg"]),
            "The codec of the pictures.",
        ),
        Input::optional(
            "width",
            side(),
            "Only together with the height. 0: automatic.",
        ),
        Input::optional(
            "height",
            side(),
            "Only together with the width. 0: automatic.",
        ),
        Input::optional(
            "rate",
            Type::Decimal {
                least: 0.0,
                most: 120.0,
                step: 1.0,
                unit: "fps",
            },
            "Pictures a second. 0: automatic.",
        ),
        Input::optional(
            "kilobits",
            whole(0, 200_000, "kbit/s"),
            "The bit rate. 0: automatic.",
        ),
        Input::optional(
            "gop",
            whole(0, 1000, ""),
            "Pictures from one key frame to the next. 0: automatic.",
        ),
        Input::optional(
            "transport",
            Type::Choice(&[settings::TRANSPORT, "tcp", "http", "secure"]),
            "How the video travels from the camera.",
        ),
        Input::optional(
            "always_runs",
            Type::YesNo,
            "Whether it runs also while nobody needs it.",
        ),
    ],
    gives: Gives::Thing(Kind::Stream),
    right: Right::Configure,
    target: Target::Many(Kind::Stream),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

const fn side() -> Type {
    whole(0, 16_384, "px")
}

#[derive(Default, Deserialize)]
pub(super) struct SetStream {
    codec: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    rate: Option<f32>,
    kilobits: Option<u32>,
    gop: Option<u32>,
    transport: Option<String>,
    always_runs: Option<bool>,
}

pub(super) async fn set_stream(this: Config, order: Order<SetStream>) -> Result<Done, ApiError> {
    let id: StreamId = order.id()?;
    let world = this.world().await?;
    let part = home(
        world.home(Kind::Stream, id.as_str()),
        Kind::Stream,
        id.as_str(),
    )?
    .1;
    let sensor = part.streams.get(id.as_str()).map(|one| one.sensor.as_str());
    let device = device_of(part, sensor.unwrap_or_default())?;
    let inputs = Arc::clone(&order.inputs);
    let wanted = id.clone();
    let edited = this.edit(device, order.trial, Password::Keep, move |tree| {
        let mut all = tree.streams.iter_mut();
        let stream = all.find(|one| one.id == wanted);
        let stream = stream.ok_or_else(|| gone(Kind::Stream, wanted.as_str()))?;
        let wish = wish(stream.wish, &inputs)?;
        let is_other = wish != stream.wish;
        stream.wish = wish;
        stream.check_wish().map_err(|broken| broken.api_error())?;
        if is_other && stream.profile == Profile::Camera {
            return Err(ApiError::new(
                "stream.not_ours",
                "The stream was not changed, because its profile was in the camera before and \
                 is never changed by this system: change it in the page of the camera itself.",
            ));
        }
        stream.always_runs = inputs.always_runs.unwrap_or(stream.always_runs);
        if let Some(way) = &inputs.transport {
            settings::set_transport(&mut tree.device, wanted.as_str(), way);
        }
        Ok(())
    });
    let (before, after) = edited.await?;
    let find = |streams: &[Stream]| streams.iter().find(|one| one.id == id).cloned();
    let shown = |device: &Device, stream: Option<Stream>| json!({ "stream": stream, "transport": settings::transport(device, id.as_str()) });
    let now = find(&after.streams);
    Ok(Done::giving(&now)?.changed(
        shown(&before.device, find(&before.streams)),
        shown(&after.device, now),
    ))
}

/// 0 and `automatic` take a wish back.
fn wish(mut wish: StreamWish, given: &SetStream) -> Result<StreamWish, ApiError> {
    if let Some(codec) = given.codec.as_deref() {
        wish.codec = match codec {
            "h264" => Some(Codec::H264),
            "h265" => Some(Codec::H265),
            "av1" => Some(Codec::Av1),
            "mjpeg" => Some(Codec::Mjpeg),
            _ => None,
        };
    }
    wish.size = match (given.width, given.height) {
        (None, None) => wish.size,
        (Some(0), Some(0)) => None,
        (Some(width), Some(height)) if width > 0 && height > 0 => {
            let side = |number| Pixels::new(number).map_err(|broken| broken.api_error());
            Some(PictureSize {
                width: side(width)?,
                height: side(height)?,
            })
        }
        _ => {
            return Err(ApiError::new(
                "stream.size_incomplete",
                "The stream was not changed, because a size needs both sides: enter width and \
                 height, or 0 for both.",
            ));
        }
    };
    let rate = given.rate.map(|rate| (rate > 0.0).then_some(rate));
    wish.rate = rate.unwrap_or(wish.rate);
    let kilobits = given.kilobits.map(|number| (number > 0).then_some(number));
    wish.kilobits = kilobits.unwrap_or(wish.kilobits);
    let gop = given.gop.map(|number| (number > 0).then_some(number));
    wish.gop = gop.unwrap_or(wish.gop);
    Ok(wish)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_changes_only_what_is_named_and_can_be_taken_back() {
        let first = SetStream {
            codec: Some("h265".to_owned()),
            width: Some(1920),
            height: Some(1080),
            rate: Some(12.0),
            ..SetStream::default()
        };
        let wished = wish(StreamWish::default(), &first).unwrap();
        assert_eq!((wished.codec, wished.rate), (Some(Codec::H265), Some(12.0)));
        assert_eq!(wished.size.unwrap().height.get(), 1080);
        assert_eq!(wish(wished, &SetStream::default()).unwrap(), wished);
        let back = SetStream {
            codec: Some(AUTOMATIC.to_owned()),
            width: Some(0),
            height: Some(0),
            rate: Some(0.0),
            ..SetStream::default()
        };
        assert_eq!(wish(wished, &back).unwrap(), StreamWish::default());
        let half = SetStream {
            width: Some(640),
            ..SetStream::default()
        };
        let refusal = wish(wished, &half).unwrap_err();
        assert_eq!(refusal.code, "stream.size_incomplete");
    }
}
