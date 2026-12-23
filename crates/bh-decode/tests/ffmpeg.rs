//! Decodes real H.264 with real libraries. `BH_FFMPEG_DIR` names the folder that holds them:
//! `cargo test -p bh-decode --test ffmpeg -- --ignored`

use std::env;
use std::path::PathBuf;

use bh_decode::{Grey, load};
use bh_media::Codec;
use bh_rtp::testing::{H264_PPS, Writer, h264_sps};

const SIDE: u32 = 64;
const DARK: u8 = 40;
const BRIGHT: u8 = 200;

/// A key frame of `SIDE` x `SIDE`, dark on its left half and bright on its right. Every block is
/// stored as plain pixels (I_PCM), so what comes out is known to the byte.
fn key_frame(id: u32) -> Vec<u8> {
    let mut slice = Writer::new(&[0x65]);
    // First block, only I slices, set 0, frame number, id of this key frame.
    slice.ue(0).ue(7).ue(0).bits(0, 4).ue(id);
    // Two flags for the frames kept, no change of quality, no filter over the edges.
    slice.bits(0, 2).ue(0).ue(1);
    let blocks = SIDE / 16;
    for block in 0..blocks * blocks {
        let bright = block % blocks >= blocks / 2;
        let luma = u32::from(if bright { BRIGHT } else { DARK });
        slice.ue(25).align();
        for _ in 0..256 {
            slice.bits(luma, 8);
        }
        for _ in 0..128 {
            slice.bits(128, 8);
        }
    }
    let unit = slice.unit();
    let mut frame = Vec::new();
    frame.extend(u32::try_from(unit.len()).unwrap_or(0).to_be_bytes());
    frame.extend(unit);
    frame
}

fn assert_halves(grey: &Grey<'_>, side: u32) {
    assert_eq!((grey.width, grey.height), (side, side));
    let side = side as usize;
    assert!(grey.stride >= side);
    assert_eq!(grey.data.len(), grey.stride * (side - 1) + side);
    for line in grey.data.chunks(grey.stride) {
        // The two pixels at the border between the halves may be a mix.
        for (at, value) in line[..side].iter().enumerate() {
            let wanted = if at < side / 2 { DARK } else { BRIGHT };
            let at_border = at + 1 == side / 2 || at == side / 2;
            assert!(at_border || value.abs_diff(wanted) <= 1, "{at}: {value}");
        }
    }
}

#[test]
#[ignore = "needs FFmpeg 6 or 7 in the folder BH_FFMPEG_DIR"]
fn a_key_frame_becomes_a_grey_picture() {
    let folder = PathBuf::from(env::var_os("BH_FFMPEG_DIR").expect("BH_FFMPEG_DIR is not set"));
    let library = load(Some(&folder)).unwrap_or_else(|error| panic!("{error}"));
    println!("{}", library.version());
    let config = [h264_sps(SIDE, SIDE), H264_PPS.to_vec()];

    // As large as it is, and made smaller.
    for widest in [SIDE, SIDE / 2] {
        let mut decoder = library.decoder(Codec::H264, &config, widest).unwrap();
        assert_eq!(decoder.feed(&key_frame(0), false), Ok(None));
        for id in [0, 1, 0] {
            let grey = decoder.feed(&key_frame(id), true).unwrap();
            assert_halves(&grey.expect("a key frame gives a picture at once"), widest);
        }

        // A broken frame does no harm, and the next key frame is decoded again.
        assert!(decoder.feed(&[0, 0, 0, 9, 1], true).is_err());
        let _ = decoder.feed(&[0, 0, 0, 3, 0x65, 0xff, 0xff], true);
        let grey = decoder.feed(&key_frame(1), true).unwrap();
        assert_halves(&grey.expect("the decoder goes on"), widest);
    }

    assert!(library.decoder(Codec::Av1, &[], SIDE).is_err());
    assert!(library.decoder(Codec::H265, &[], SIDE).is_ok());
}
