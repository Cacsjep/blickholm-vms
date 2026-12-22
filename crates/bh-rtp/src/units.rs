//! What H.264 and H.265 have in common: a picture is a row of units, some of which are parameter
//! sets. The bits that differ are in `h264` and `h265`.

use bh_media::{
    Codec, Format, MAX_FRAME_BYTES, MAX_PARAMETER_SET_BYTES, MAX_PARAMETER_SETS, MAX_UNITS,
    PictureSize, StartPoint, StreamConfig,
};

use crate::{h264, h265, sps};

/// In the order a decoder wants them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetKind {
    Video,
    Sequence,
    Picture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Set(SetKind),
    /// A piece of the picture itself. `first`: it holds the upper left corner.
    Slice {
        start: StartPoint,
        first: bool,
    },
    Other,
}

pub(crate) fn kind(codec: Codec, unit: &[u8]) -> Kind {
    match codec {
        Codec::H264 => h264::kind(unit),
        Codec::H265 => h265::kind(unit),
        _ => Kind::Other,
    }
}

/// Puts units together, whole ones and pieces, each with its length in front.
#[derive(Default)]
pub(crate) struct Builder {
    bytes: Vec<u8>,
    units: usize,
    /// Where the unit begins whose pieces are still coming.
    open: Option<usize>,
    broken: bool,
}

impl Builder {
    pub fn whole(&mut self, unit: &[u8]) {
        self.begin(unit);
        self.end();
    }

    pub fn begin(&mut self, piece: &[u8]) {
        self.units += 1;
        if self.open.is_some() || self.units > MAX_UNITS {
            self.broken = true;
        }
        if self.broken {
            return;
        }
        self.open = Some(self.bytes.len());
        self.bytes.extend([0; 4]);
        self.more(piece);
    }

    pub fn more(&mut self, piece: &[u8]) {
        if self.open.is_none() || self.bytes.len() + piece.len() > MAX_FRAME_BYTES {
            self.broken = true;
        }
        if !self.broken {
            self.bytes.extend(piece);
        }
    }

    pub fn end(&mut self) {
        let closed = self.open.take().and_then(|at| {
            let unit = self.bytes.get_mut(at..)?;
            let length = u32::try_from(unit.len().checked_sub(4)?).ok()?;
            *unit.first_chunk_mut()? = length.to_be_bytes();
            (length > 0).then_some(())
        });
        if closed.is_none() {
            self.broken = true;
        }
    }

    /// The camera sent something that does not fit together.
    pub fn spoil(&mut self) {
        self.broken = true;
    }

    /// The row of units, or `None` when it is not whole.
    pub fn bytes(&self) -> Option<&[u8]> {
        (!self.broken && self.open.is_none()).then_some(self.bytes.as_slice())
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// The parameter sets a stream uses now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Sets {
    video: Vec<Vec<u8>>,
    sequence: Vec<Vec<u8>>,
    picture: Vec<Vec<u8>>,
}

impl Sets {
    pub fn of(config: &StreamConfig) -> Self {
        let mut sets = Self::default();
        let known = config.parameter_sets().iter();
        let given: Vec<_> = known.filter_map(|unit| set(config.codec(), unit)).collect();
        sets.learn(&given);
        sets
    }

    /// Takes the sets that came together. Those of one kind replace all there were of it, so
    /// none of an older picture size stays behind. Says whether anything changed.
    pub fn learn(&mut self, given: &[(SetKind, &[u8])]) -> bool {
        let bytes: usize = given.iter().map(|(_, unit)| unit.len()).sum();
        if given.len() > MAX_PARAMETER_SETS || bytes > MAX_PARAMETER_SET_BYTES {
            return false;
        }
        let mut changed = false;
        for (which, known) in [
            (SetKind::Video, &mut self.video),
            (SetKind::Sequence, &mut self.sequence),
            (SetKind::Picture, &mut self.picture),
        ] {
            let mut new: Vec<Vec<u8>> = Vec::new();
            for (_, unit) in given.iter().filter(|(kind, _)| *kind == which) {
                if !new.iter().any(|there| there == unit) {
                    new.push(unit.to_vec());
                }
            }
            if !new.is_empty() && new != *known {
                *known = new;
                changed = true;
            }
        }
        changed
    }

    /// `None` as long as a set is missing or the size of the picture cannot be read.
    pub fn config(&self, codec: Codec) -> Option<StreamConfig> {
        let sequence = self.sequence.first()?;
        let size: PictureSize = match codec {
            Codec::H264 => sps::h264_size(sequence)?,
            Codec::H265 if !self.video.is_empty() => sps::h265_size(sequence)?,
            _ => return None,
        };
        if self.picture.is_empty() {
            return None;
        }
        let all = [&self.video, &self.sequence, &self.picture];
        let all = all.into_iter().flatten().cloned().collect();
        StreamConfig::new(codec, Format::Picture(size), all).ok()
    }
}

/// The configuration that parameter sets make, in whatever order they are. `None` when one is
/// missing or the size of the picture cannot be read.
pub fn config_of(codec: Codec, units: &[Vec<u8>]) -> Option<StreamConfig> {
    let mut sets = Sets::default();
    let given: Vec<_> = units.iter().filter_map(|unit| set(codec, unit)).collect();
    sets.learn(&given);
    sets.config(codec)
}

fn set(codec: Codec, unit: &[u8]) -> Option<(SetKind, &[u8])> {
    match kind(codec, unit) {
        Kind::Set(which) => Some((which, unit)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{H264_PPS, H265_SPS, h264_sps};

    #[test]
    fn units_are_put_together() {
        let mut builder = Builder::default();
        builder.whole(&[1, 2]);
        builder.begin(&[3]);
        assert_eq!(builder.bytes(), None);
        builder.more(&[4, 5]);
        builder.end();
        let bytes = [0, 0, 0, 2, 1, 2, 0, 0, 0, 3, 3, 4, 5];
        assert_eq!(builder.bytes(), Some(&bytes[..]));
        assert_eq!(builder.into_bytes(), bytes);
    }

    #[test]
    fn what_does_not_fit_together_spoils_the_picture() {
        let wrong: [fn(&mut Builder); 6] = [
            |builder| builder.more(&[1]),
            |builder| builder.end(),
            |builder| builder.whole(&[]),
            |builder| {
                builder.begin(&[1]);
                builder.whole(&[1]);
            },
            |builder| (0..=MAX_UNITS).for_each(|_| builder.whole(&[1])),
            |builder| {
                builder.begin(&[1]);
                builder.more(&vec![0; MAX_FRAME_BYTES]);
                builder.end();
            },
        ];
        for (number, wrong) in wrong.into_iter().enumerate() {
            let mut builder = Builder::default();
            wrong(&mut builder);
            builder.whole(&[1]);
            assert_eq!(builder.bytes(), None, "{number}");
        }
    }

    #[test]
    fn sets_change_only_with_their_content() {
        let (small, large) = (h264_sps(640, 360), h264_sps(1280, 720));
        let mut sets = Sets::default();
        assert!(sets.learn(&[(SetKind::Sequence, &small)]));
        assert_eq!(sets.config(Codec::H264), None);
        assert!(sets.learn(&[(SetKind::Picture, &H264_PPS), (SetKind::Picture, &H264_PPS)]));
        assert!(!sets.learn(&[(SetKind::Sequence, &small), (SetKind::Picture, &H264_PPS)]));
        let config = sets.config(Codec::H264).unwrap();
        assert_eq!(config.parameter_sets(), [small, H264_PPS.to_vec()]);
        assert_eq!(Sets::of(&config), sets);

        assert!(sets.learn(&[(SetKind::Sequence, &large)]));
        let config = sets.config(Codec::H264).unwrap();
        let size = PictureSize::new(1280, 720).unwrap();
        assert_eq!(config.format(), Format::Picture(size));

        let huge = vec![0; MAX_PARAMETER_SET_BYTES + 1];
        assert!(!sets.learn(&[(SetKind::Sequence, &huge)]));
    }

    #[test]
    fn h265_needs_all_three() {
        let mut sets = Sets::default();
        sets.learn(&[
            (SetKind::Sequence, &H265_SPS),
            (SetKind::Picture, &[0x44, 1, 2]),
        ]);
        assert_eq!(sets.config(Codec::H265), None);
        sets.learn(&[(SetKind::Video, &[0x40, 1, 2])]);
        let config = sets.config(Codec::H265).unwrap();
        assert_eq!(config.parameter_sets().len(), 3);
        assert_eq!(config.parameter_sets()[0], [0x40, 1, 2]);
    }
}
