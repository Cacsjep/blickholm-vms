//! Chooses the values for an encoder of our own, from what a person wants and the camera can.

use bh_driver::WantedStream;
use bh_media::{Codec, PictureSize};

use crate::profile::{Encoder, Options, codec};
use crate::soap::Purpose;

/// How wide the small stream is, about.
const SMALL_WIDTH: u32 = 640;
/// When nobody asks for a rate.
const USUAL_RATE: f32 = 25.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Large,
    Small,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Self::Large => "large",
            Self::Small => "small",
        }
    }
}

impl Encoder {
    /// What a refusal of these settings is about.
    pub(crate) fn setting(&self) -> Purpose {
        let size = self.size.map(|size| size.to_string()).unwrap_or_default();
        Purpose::Setting {
            setting: "stream.encoder",
            value: format!("{} {size}", self.encoding).trim().to_owned(),
        }
    }
}

/// `now` with other values, or `None` when this encoder cannot make what is wanted. `large` is
/// the size of the large stream, whose shape the small one takes over.
pub(crate) fn choose(
    options: &[Options],
    wanted: &WantedStream,
    part: Part,
    large: Option<PictureSize>,
    now: &Encoder,
) -> Option<Encoder> {
    // Every browser plays H.264; whether it plays H.265 depends on the computer.
    let order = wanted
        .codec
        .map_or_else(|| vec![Codec::H264, Codec::H265], |codec| vec![codec]);
    let options = order.into_iter().find_map(|wanted| {
        options
            .iter()
            .find(|option| codec(&option.encoding) == Some(wanted) && !option.sizes.is_empty())
    })?;
    let rate = nearest(&options.rates, wanted.rate.unwrap_or(USUAL_RATE)).or(now.rate);
    let same_codec = codec(&options.encoding) == now.codec;
    // A level is kept only where the camera lists it, or lists none and the codec stays.
    let level = now
        .rest
        .level
        .as_ref()
        .filter(|level| match options.levels.as_slice() {
            [] => same_codec,
            levels => levels.contains(level),
        })
        .or_else(|| {
            ["High", "Main"]
                .iter()
                .find_map(|good| options.levels.iter().find(|level| level == good))
        })
        .or_else(|| options.levels.first());
    let mut chosen = now.clone();
    chosen.codec = codec(&options.encoding);
    chosen.encoding.clone_from(&options.encoding);
    chosen.size = size(&options.sizes, wanted.size, part, large);
    chosen.rate = rate;
    chosen.gop = gop(rate, options);
    chosen.rest.level = level.cloned();
    chosen.bitrate = match (now.bitrate, options.bitrate) {
        (Some(now), Some((min, max))) => Some(now.clamp(min, max)),
        (now, range) => now.or(range.map(|(_, max)| max)),
    };
    if options.dynamic_gop || now.dynamic_gop.is_some() {
        chosen.dynamic_gop = Some(false);
    }
    Some(chosen)
}

/// The length that gives one key frame each second, as far as the camera allows it.
pub(crate) fn gop(rate: Option<f32>, options: &Options) -> Option<u32> {
    let one_second = (rate.unwrap_or(USUAL_RATE).round() as u32).max(1);
    Some(match options.gop {
        Some((min, max)) if min <= max => one_second.clamp(min, max),
        _ => one_second,
    })
}

/// The options for the codec an encoder is set to.
pub(crate) fn options_of<'a>(options: &'a [Options], encoder: &Encoder) -> Option<&'a Options> {
    options
        .iter()
        .find(|option| option.encoding == encoder.encoding)
}

fn nearest(rates: &[f32], wanted: f32) -> Option<f32> {
    rates
        .iter()
        .copied()
        .min_by(|one, other| (one - wanted).abs().total_cmp(&(other - wanted).abs()))
}

fn size(
    sizes: &[PictureSize],
    wanted: Option<PictureSize>,
    part: Part,
    large: Option<PictureSize>,
) -> Option<PictureSize> {
    let largest = sizes.iter().copied().max_by_key(|size| area(*size));
    match (wanted, part) {
        (Some(wanted), _) => sizes.iter().copied().min_by_key(|size| {
            size.width().abs_diff(wanted.width()) + size.height().abs_diff(wanted.height())
        }),
        (None, Part::Large) => largest,
        (None, Part::Small) => {
            let shape = large.or(largest)?;
            sizes.iter().copied().min_by_key(|size| {
                let other_shape = !same_shape(*size, shape);
                (other_shape, from_small(*size))
            })
        }
    }
}

pub(crate) fn area(size: PictureSize) -> u64 {
    u64::from(size.width()) * u64::from(size.height())
}

/// Within 2 %: small sizes are rounded to whole blocks.
fn same_shape(one: PictureSize, other: PictureSize) -> bool {
    let first = u64::from(one.width()) * u64::from(other.height());
    let second = u64::from(other.width()) * u64::from(one.height());
    first.abs_diff(second) * 50 <= first.max(second)
}

/// How far a size is from what the small stream usually has.
pub(crate) fn from_small(size: PictureSize) -> u32 {
    size.width().abs_diff(SMALL_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Rest;

    fn sizes(list: &[(u32, u32)]) -> Vec<PictureSize> {
        list.iter()
            .map(|(width, height)| PictureSize::new(*width, *height).unwrap())
            .collect()
    }

    fn options(encoding: &str) -> Options {
        Options {
            encoding: encoding.to_owned(),
            sizes: sizes(&[(640, 480), (3840, 2160), (640, 360), (320, 180)]),
            rates: vec![30.0, 15.0, 1.0],
            gop: Some((1, 20)),
            bitrate: Some((100, 2000)),
            levels: vec!["Main".to_owned(), "High".to_owned()],
            dynamic_gop: true,
        }
    }

    fn now() -> Encoder {
        Encoder {
            token: "e".to_owned(),
            encoding: "JPEG".to_owned(),
            codec: Some(Codec::Mjpeg),
            size: None,
            rate: None,
            bitrate: Some(9000),
            gop: None,
            dynamic_gop: None,
            max_gop: None,
            rest: Rest {
                level: Some("Odd".to_owned()),
                ..Rest::default()
            },
        }
    }

    #[test]
    fn without_a_wish_both_are_h264() {
        let both = [options("H264"), options("H265")];
        let wanted = WantedStream::default();
        let large = choose(&both, &wanted, Part::Large, None, &now()).unwrap();
        assert_eq!(large.encoding, "H264");
        assert_eq!(large.size, sizes(&[(3840, 2160)]).pop());
        assert_eq!(large.rate, Some(30.0));
        assert_eq!(large.gop, Some(20));
        assert_eq!(large.dynamic_gop, Some(false));
        assert_eq!(large.bitrate, Some(2000));
        assert_eq!(large.rest.level.as_deref(), Some("High"));

        let only = choose(&both[1..], &wanted, Part::Large, None, &now()).unwrap();
        assert_eq!(only.codec, Some(Codec::H265));

        let small = choose(&both, &wanted, Part::Small, large.size, &now()).unwrap();
        assert_eq!(small.codec, Some(Codec::H264));
        assert_eq!(small.size, sizes(&[(640, 360)]).pop());
    }

    #[test]
    fn a_wish_is_followed_as_far_as_it_goes() {
        let wanted = WantedStream {
            codec: Some(Codec::H264),
            size: PictureSize::new(700, 500).ok(),
            rate: Some(12.0),
        };
        let chosen = choose(&[options("H264")], &wanted, Part::Large, None, &now()).unwrap();
        assert_eq!(chosen.size, sizes(&[(640, 480)]).pop());
        assert_eq!(chosen.rate, Some(15.0));
        assert_eq!(chosen.gop, Some(15));
        assert!(choose(&[options("H265")], &wanted, Part::Large, None, &now()).is_none());
        assert!(choose(&[], &wanted, Part::Large, None, &now()).is_none());
    }
}
