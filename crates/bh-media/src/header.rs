//! The 32 bytes before each frame on a media connection, big-endian. The codec is not in them:
//! they name by its number the `config` message that describes the stream.

use crate::error::MediaError;
use crate::frame::MAX_FRAME_BYTES;
use crate::time::UtcMicros;

pub const HEADER_BYTES: usize = 32;

/// The kinds start at 1, so a row of zeros is not a header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Video,
    Sound,
    Metadata,
    File,
}

impl FrameKind {
    fn to_byte(self) -> u8 {
        match self {
            Self::Video => 1,
            Self::Sound => 2,
            Self::Metadata => 3,
            Self::File => 4,
        }
    }

    fn from_byte(byte: u8) -> Result<Self, MediaError> {
        match byte {
            1 => Ok(Self::Video),
            2 => Ok(Self::Sound),
            3 => Ok(Self::Metadata),
            4 => Ok(Self::File),
            given => Err(MediaError::UnknownKind { given }),
        }
    }
}

/// Bit 0 is the first, bit 5 the last. The two others are refused: a sender that sets them
/// speaks a later form.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub start_point: bool,
    pub decode_only: bool,
    pub last_known_picture: bool,
    pub gap_before: bool,
    pub loss_before: bool,
    pub last_of_answer: bool,
}

impl Flags {
    fn to_byte(self) -> u8 {
        [
            self.start_point,
            self.decode_only,
            self.last_known_picture,
            self.gap_before,
            self.loss_before,
            self.last_of_answer,
        ]
        .into_iter()
        .rev()
        .fold(0, |byte, set| (byte << 1) | u8::from(set))
    }

    fn from_byte(byte: u8) -> Result<Self, MediaError> {
        if byte >> 6 != 0 {
            return Err(MediaError::UnknownFlags { given: byte });
        }
        let bit = |number: u8| (byte >> number) & 1 == 1;
        Ok(Self {
            start_point: bit(0),
            decode_only: bit(1),
            last_known_picture: bit(2),
            gap_before: bit(3),
            loss_before: bit(4),
            last_of_answer: bit(5),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameHeader {
    pub kind: FrameKind,
    pub flags: Flags,
    pub track: u16,
    pub request: u32,
    /// When the frame is shown.
    pub time: UtcMicros,
    pub duration_micros: u32,
    /// The number of the `config` message it is decoded with.
    pub config: u32,
    /// Bytes that follow the header.
    pub length: u32,
    pub sequence: u32,
}

impl FrameHeader {
    pub fn to_bytes(&self) -> Result<[u8; HEADER_BYTES], MediaError> {
        payload_length(self.length)?;
        let fields: [&[u8]; 8] = [
            &[self.kind.to_byte(), self.flags.to_byte()],
            &self.track.to_be_bytes(),
            &self.request.to_be_bytes(),
            &self.time.get().to_be_bytes(),
            &self.duration_micros.to_be_bytes(),
            &self.config.to_be_bytes(),
            &self.length.to_be_bytes(),
            &self.sequence.to_be_bytes(),
        ];
        let mut bytes = [0; HEADER_BYTES];
        for (to, from) in bytes.iter_mut().zip(fields.into_iter().flatten()) {
            *to = *from;
        }
        Ok(bytes)
    }

    pub fn from_bytes(bytes: &[u8; HEADER_BYTES]) -> Result<Self, MediaError> {
        let mut rest = bytes.as_slice();
        let [kind, flags] = take(&mut rest)?;
        let header = Self {
            kind: FrameKind::from_byte(kind)?,
            flags: Flags::from_byte(flags)?,
            track: u16::from_be_bytes(take(&mut rest)?),
            request: u32::from_be_bytes(take(&mut rest)?),
            time: UtcMicros::new(i64::from_be_bytes(take(&mut rest)?))?,
            duration_micros: u32::from_be_bytes(take(&mut rest)?),
            config: u32::from_be_bytes(take(&mut rest)?),
            length: u32::from_be_bytes(take(&mut rest)?),
            sequence: u32::from_be_bytes(take(&mut rest)?),
        };
        payload_length(header.length)?;
        Ok(header)
    }

    /// Splits a message that holds one frame, no byte more and none less.
    pub fn split(message: &[u8]) -> Result<(Self, &[u8]), MediaError> {
        let (header, payload) = message
            .split_first_chunk()
            .ok_or(MediaError::HeaderTooShort { got: message.len() })?;
        let header = Self::from_bytes(header)?;
        let announced = payload_length(header.length)?;
        if announced != payload.len() {
            return Err(MediaError::WrongLength {
                announced,
                got: payload.len(),
            });
        }
        Ok((header, payload))
    }
}

fn payload_length(length: u32) -> Result<usize, MediaError> {
    let bytes = usize::try_from(length).unwrap_or(usize::MAX);
    if bytes > MAX_FRAME_BYTES {
        return Err(MediaError::TooLarge { bytes });
    }
    Ok(bytes)
}

fn take<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], MediaError> {
    let (field, behind) = rest
        .split_first_chunk()
        .ok_or(MediaError::HeaderTooShort { got: rest.len() })?;
    *rest = behind;
    Ok(*field)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> FrameHeader {
        FrameHeader {
            kind: FrameKind::Video,
            flags: Flags {
                start_point: true,
                last_of_answer: true,
                ..Flags::default()
            },
            track: 0x0203,
            request: 0x0405_0607,
            time: UtcMicros::new(0x0005_0a0b_0c0d_0e0f).unwrap(),
            duration_micros: 0x1011_1213,
            config: 0x1415_1617,
            length: 3,
            sequence: 0x1c1d_1e1f,
        }
    }

    #[test]
    fn each_field_has_its_place() {
        let expected = [
            1, 0b10_0001, 2, 3, 4, 5, 6, 7, 0, 5, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,
            22, 23, 0, 0, 0, 3, 28, 29, 30, 31,
        ];
        assert_eq!(header().to_bytes().unwrap(), expected);
    }

    #[test]
    fn a_header_comes_back_as_it_was() {
        for kind in [
            FrameKind::Video,
            FrameKind::Sound,
            FrameKind::Metadata,
            FrameKind::File,
        ] {
            for bits in 0..64 {
                let flags = Flags::from_byte(bits).unwrap();
                assert_eq!(flags.to_byte(), bits);
                let sent = FrameHeader {
                    kind,
                    flags,
                    ..header()
                };
                let mut message = sent.to_bytes().unwrap().to_vec();
                message.extend([7, 8, 9]);
                assert_eq!(FrameHeader::split(&message), Ok((sent, &[7, 8, 9][..])));
            }
        }
    }

    #[test]
    fn a_message_of_another_length_is_refused() {
        let mut message = header().to_bytes().unwrap().to_vec();
        message.extend([7, 8, 9]);
        for end in 0..message.len() {
            assert!(FrameHeader::split(&message[..end]).is_err(), "{end}");
        }
        message.push(10);
        assert_eq!(
            FrameHeader::split(&message),
            Err(MediaError::WrongLength {
                announced: 3,
                got: 4
            })
        );
    }

    #[test]
    fn values_there_are_not_are_refused() {
        let good = header().to_bytes().unwrap();
        // Byte, value: no such kind, unused flags, a time before 1970, a length of 4 GB.
        for (at, value) in [(0, 0), (0, 5), (1, 0x40), (1, 0x80), (8, 0x80), (24, 0xff)] {
            let mut bytes = good;
            bytes[at] = value;
            assert!(FrameHeader::from_bytes(&bytes).is_err(), "{at} {value}");
        }
    }

    #[test]
    fn a_length_over_the_limit_is_not_sent() {
        let header = FrameHeader {
            length: u32::MAX,
            ..header()
        };
        assert!(matches!(
            header.to_bytes(),
            Err(MediaError::TooLarge { .. })
        ));
    }
}
