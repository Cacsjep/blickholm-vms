//! Units as FFmpeg takes them: each behind a start code (Annex B). We hold frames with 4 bytes of
//! length before each unit and parameter sets with nothing; a start code can have 4 bytes too, so
//! a frame is changed where it lies.

use bh_media::{MAX_PARAMETER_SET_BYTES, MAX_PARAMETER_SETS, MediaError};

const START: [u8; 4] = [0, 0, 0, 1];

/// The parameter sets of a `StreamConfig`, one behind the other.
pub(crate) fn joined(sets: &[Vec<u8>]) -> Result<Vec<u8>, MediaError> {
    let bytes: usize = sets.iter().map(Vec::len).sum();
    if sets.len() > MAX_PARAMETER_SETS
        || bytes > MAX_PARAMETER_SET_BYTES
        || sets.iter().any(Vec::is_empty)
    {
        return Err(MediaError::BadParameterSets);
    }
    let mut out = Vec::with_capacity(bytes + sets.len() * START.len());
    for set in sets {
        out.extend(START);
        out.extend(set);
    }
    Ok(out)
}

/// Puts a start code in the place of every length. Bytes that are no units are refused, and are
/// then changed in part.
pub(crate) fn mark(frame: &mut [u8]) -> Result<(), MediaError> {
    let mut rest = frame;
    while !rest.is_empty() {
        let (length, behind) = rest
            .split_first_chunk_mut::<4>()
            .ok_or(MediaError::BrokenUnits)?;
        let bytes =
            usize::try_from(u32::from_be_bytes(*length)).map_err(|_| MediaError::BrokenUnits)?;
        if bytes == 0 {
            return Err(MediaError::BrokenUnits);
        }
        *length = START;
        (_, rest) = behind
            .split_at_mut_checked(bytes)
            .ok_or(MediaError::BrokenUnits)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_become_start_codes() {
        let mut frame = [0, 0, 0, 2, 7, 8, 0, 0, 0, 1, 9];
        mark(&mut frame).unwrap();
        assert_eq!(frame, [0, 0, 0, 1, 7, 8, 0, 0, 0, 1, 9]);
    }

    #[test]
    fn broken_units_are_refused() {
        for frame in [
            &[0, 0, 0][..],
            &[0, 0, 0, 0],
            &[0, 0, 0, 2, 7],
            &[255, 255, 255, 255, 7],
            &[0, 0, 0, 1, 7, 0, 0],
        ] {
            assert_eq!(mark(&mut frame.to_vec()), Err(MediaError::BrokenUnits));
        }
    }

    #[test]
    fn parameter_sets_are_joined_within_their_limits() {
        assert_eq!(
            joined(&[vec![7, 1], vec![8]]).unwrap(),
            [0, 0, 0, 1, 7, 1, 0, 0, 0, 1, 8]
        );
        assert!(joined(&[]).unwrap().is_empty());
        for sets in [
            vec![vec![]],
            vec![vec![1]; MAX_PARAMETER_SETS + 1],
            vec![vec![1; MAX_PARAMETER_SET_BYTES], vec![1]],
        ] {
            assert_eq!(joined(&sets), Err(MediaError::BadParameterSets));
        }
    }
}
