//! Which stream of a camera is sent.

use bh_model::device::SensorUses;
use bh_model::stream::{SMALL_ENOUGH, Stream, StreamUse, serving};

use super::message::Wanted;

/// `width`: of the picture's place. The small stream is enough when it fills it; without a
/// width it is not known, and the large one is sent.
pub(super) fn choose<'a>(
    wanted: Wanted,
    width: u32,
    uses: &SensorUses,
    streams: &'a [Stream],
) -> Option<&'a Stream> {
    let of = |one: StreamUse| serving(one, uses.of(one), streams);
    let chosen = match wanted {
        Wanted::Live => of(StreamUse::Live),
        Wanted::LiveSmall => of(StreamUse::LiveSmall),
        Wanted::Analysis => of(StreamUse::Analysis),
        Wanted::Recording => of(StreamUse::Recording),
        Wanted::Auto => {
            let small = of(StreamUse::LiveSmall).filter(|small| {
                let size = small
                    .offer
                    .size
                    .map_or(SMALL_ENOUGH, |size| size.width.get());
                width > 0 && width <= u32::from(size)
            });
            small.or_else(|| of(StreamUse::Live))
        }
    };
    // A choice can name a stream that is gone.
    chosen.or_else(|| of(StreamUse::Recording))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{LARGE, SMALL, sensor, streams};

    #[test]
    fn a_small_cell_gets_the_small_stream() {
        let (sensor, streams) = (sensor(), streams());
        let id = |wanted, width| {
            let chosen = choose(wanted, width, &sensor.uses, &streams);
            chosen.unwrap().id.as_str().to_owned()
        };
        assert_eq!(id(Wanted::Auto, 480), SMALL);
        assert_eq!(id(Wanted::Auto, 640), SMALL);
        assert_eq!(id(Wanted::Auto, 960), LARGE);
        assert_eq!(id(Wanted::Auto, 0), LARGE);
        assert_eq!(id(Wanted::LiveSmall, 3840), SMALL);
        assert_eq!(id(Wanted::Recording, 100), LARGE);
        assert!(choose(Wanted::Auto, 480, &sensor.uses, &[]).is_none());
    }
}
