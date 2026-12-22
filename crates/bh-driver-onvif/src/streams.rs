//! The settings of a stream: those of the encoder in its profile. A profile that shares its
//! encoder changes with it.

use bh_driver::{Allowed, Setting, SettingValue};
use bh_media::PictureSize;
use bh_onvif::{Encoder, Options};

use crate::values::{range, setting};

const CODEC: &str = "stream.codec";
const SIZE: &str = "stream.size";
const RATE: &str = "stream.rate";
const GOP: &str = "stream.gop";
const DYNAMIC: &str = "stream.gop_dynamic";
const BITRATE: &str = "stream.bitrate";

fn size_text(size: PictureSize) -> SettingValue {
    SettingValue::Text(format!("{}x{}", size.width(), size.height()))
}

fn codec_text(encoding: &str, codec: Option<impl ToString>) -> SettingValue {
    SettingValue::Text(codec.map_or_else(|| encoding.to_owned(), |codec| codec.to_string()))
}

/// The options for the codec an encoder is set to.
fn options_of<'a>(encoder: &Encoder, options: &'a [Options]) -> Option<&'a Options> {
    let mut options = options.iter();
    options.find(|option| option.encoding == encoder.encoding)
}

/// A value the camera does not tell is left out, and so cannot be changed.
pub(crate) fn settings(encoder: &Encoder, options: &[Options]) -> Vec<Setting> {
    let now = options_of(encoder, options);
    let one_of = |values: Vec<SettingValue>| {
        if values.is_empty() {
            Allowed::Any
        } else {
            Allowed::OneOf(values)
        }
    };
    let limits = |limits: Option<(u32, u32)>| {
        limits.map_or(Allowed::Any, |(min, max)| {
            range(min.into(), max.into(), Some(1.0))
        })
    };
    let codecs = options.iter();
    let codecs = codecs.map(|option| codec_text(&option.encoding, option.codec()));
    let mut settings = vec![setting(
        CODEC,
        codec_text(&encoder.encoding, encoder.codec),
        one_of(codecs.collect()),
    )];
    settings.extend(encoder.size.map(|size| {
        let sizes = now.map(|now| now.sizes.iter().copied().map(size_text).collect());
        setting(SIZE, size_text(size), one_of(sizes.unwrap_or_default()))
    }));
    settings.extend(encoder.rate.map(|rate| {
        let decimal = |rate: f32| SettingValue::Decimal(rate.into());
        let rates = now.map(|now| now.rates.iter().copied().map(decimal).collect());
        let mut rate = setting(RATE, decimal(rate), one_of(rates.unwrap_or_default()));
        rate.unit = Some("1/s".to_owned());
        rate
    }));
    settings.extend(encoder.gop.map(|gop| {
        let allowed = limits(now.and_then(|now| now.gop));
        setting(GOP, SettingValue::Whole(gop.into()), allowed)
    }));
    settings.extend(
        encoder
            .dynamic_gop
            .map(|on| setting(DYNAMIC, SettingValue::Switch(on), Allowed::Any)),
    );
    settings.extend(encoder.bitrate.map(|bitrate| {
        let allowed = limits(now.and_then(|now| now.bitrate));
        let mut bitrate = setting(BITRATE, SettingValue::Whole(bitrate.into()), allowed);
        bitrate.unit = Some("kbit/s".to_owned());
        bitrate
    }));
    // A camera begins a stream again after any of these.
    settings
        .iter_mut()
        .for_each(|setting| setting.restarts = true);
    settings
}

/// `value` has been checked against `settings`. `None`: it is no value for this key.
pub(crate) fn changed(
    encoder: &Encoder,
    options: &[Options],
    key: &str,
    value: &SettingValue,
) -> Option<Encoder> {
    let mut wanted = encoder.clone();
    let whole = |number: i64| u32::try_from(number).ok();
    match (key, value) {
        (CODEC, value) => {
            let option = options
                .iter()
                .find(|option| codec_text(&option.encoding, option.codec()) == *value)?;
            wanted.use_codec(option);
            fit(&mut wanted, option);
        }
        (SIZE, SettingValue::Text(text)) => {
            let (width, height) = text.split_once('x')?;
            let size = PictureSize::new(width.parse().ok()?, height.parse().ok()?);
            wanted.size = Some(size.ok()?);
        }
        (RATE, SettingValue::Decimal(rate)) => wanted.rate = Some(*rate as f32),
        (GOP, SettingValue::Whole(gop)) => wanted.gop = Some(whole(*gop)?),
        (DYNAMIC, SettingValue::Switch(on)) => wanted.dynamic_gop = Some(*on),
        (BITRATE, SettingValue::Whole(bitrate)) => wanted.bitrate = Some(whole(*bitrate)?),
        _ => return None,
    }
    Some(wanted)
}

/// Another codec has other limits. What does not fit them would make the camera refuse all.
fn fit(encoder: &mut Encoder, option: &Options) {
    if encoder
        .size
        .is_none_or(|size| !option.sizes.contains(&size))
    {
        let area = |size: &PictureSize| u64::from(size.width()) * u64::from(size.height());
        encoder.size = option
            .sizes
            .iter()
            .copied()
            .max_by_key(area)
            .or(encoder.size);
    }
    let rate = encoder.rate.unwrap_or(25.0);
    let nearest = option
        .rates
        .iter()
        .copied()
        .min_by(|one, other| (one - rate).abs().total_cmp(&(other - rate).abs()));
    encoder.rate = nearest.or(encoder.rate);
    let within = |value: Option<u32>, limits: Option<(u32, u32)>| match limits {
        Some((min, max)) if min <= max => value.map(|value| value.clamp(min, max)),
        _ => value,
    };
    encoder.gop = within(encoder.gop, option.gop);
    encoder.bitrate = within(encoder.bitrate, option.bitrate);
}
