use super::*;

fn size(width: i64, height: i64) -> PictureSize {
    PictureSize {
        width: Pixels::new(width).unwrap(),
        height: Pixels::new(height).unwrap(),
    }
}

/// Stream `number` of the sensor the tests share.
pub(crate) fn stream(number: u8, offers: Option<(i64, i64)>) -> Stream {
    Stream {
        id: StreamId::parse(&format!("00000000-0000-4000-8000-0000000000{number:02}")).unwrap(),
        sensor: SensorId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap(),
        key: DriverKey::parse(&format!("profile_{number}")).unwrap(),
        name: DisplayName::parse(&format!("Stream {number}")).unwrap(),
        profile: Profile::Ours,
        wish: StreamWish::default(),
        always_runs: false,
        offer: StreamOffer {
            size: offers.map(|(width, height)| size(width, height)),
            ..StreamOffer::default()
        },
    }
}

fn automatic(wanted: StreamUse, streams: &[Stream]) -> Option<&str> {
    let found = serving(wanted, &Choice::Automatic, streams)?;
    Some(found.name.as_str())
}

#[test]
fn automatic_takes_the_largest_or_the_smallest_that_is_large_enough() {
    let streams = [
        stream(1, Some((320, 180))),
        stream(2, Some((3840, 2160))),
        stream(3, Some((640, 360))),
        stream(4, Some((1280, 720))),
        stream(5, None),
        stream(6, Some((3840, 2160))),
    ];
    for wanted in [StreamUse::Recording, StreamUse::Live] {
        assert_eq!(automatic(wanted, &streams), Some("Stream 2"));
    }
    for wanted in [StreamUse::LiveSmall, StreamUse::Analysis] {
        assert_eq!(automatic(wanted, &streams), Some("Stream 3"));
    }
}

#[test]
fn a_picture_that_stands_upright_is_measured_by_its_longer_side() {
    let streams = [stream(1, Some((1080, 1920))), stream(2, Some((360, 640)))];
    assert_eq!(automatic(StreamUse::Analysis, &streams), Some("Stream 2"));
}

#[test]
fn without_a_small_one_the_largest_serves_and_without_sizes_the_first() {
    let tiny = [stream(1, Some((160, 90))), stream(2, Some((320, 180)))];
    assert_eq!(automatic(StreamUse::Analysis, &tiny), Some("Stream 2"));
    let unknown = [stream(1, None), stream(2, None)];
    for wanted in [StreamUse::Live, StreamUse::LiveSmall] {
        assert_eq!(automatic(wanted, &unknown), Some("Stream 1"));
        assert_eq!(automatic(wanted, &[]), None);
    }
}

fn profile(number: u8, whose: Profile, codec: Codec, offers: (i64, i64)) -> Stream {
    let mut stream = stream(number, Some(offers));
    stream.profile = whose;
    stream.offer.codec = Some(codec);
    stream
}

#[test]
fn among_equal_ones_ours_comes_first_then_h264_and_jpeg_never() {
    let full = (1920, 1080);
    let mut streams = vec![
        profile(1, Profile::Camera, Codec::Mjpeg, full),
        profile(2, Profile::Camera, Codec::H265, full),
        profile(3, Profile::Camera, Codec::H264, full),
        profile(4, Profile::Ours, Codec::H264, full),
        profile(5, Profile::Ours, Codec::H264, (640, 360)),
    ];
    for (wanted, name) in [
        (StreamUse::Recording, "Stream 4"),
        (StreamUse::Live, "Stream 4"),
        (StreamUse::LiveSmall, "Stream 5"),
        (StreamUse::Analysis, "Stream 5"),
    ] {
        assert_eq!(automatic(wanted, &streams), Some(name), "{wanted:?}");
    }
    // Without ours, for every use: H.264, then H.265, and nothing when only JPEG is left.
    for left in [Some("Stream 3"), Some("Stream 2"), None] {
        streams.truncate(streams.len().min(3));
        for wanted in [StreamUse::Recording, StreamUse::Analysis] {
            assert_eq!(automatic(wanted, &streams), left, "{wanted:?}");
        }
        streams.pop();
    }
}

#[test]
fn a_chosen_stream_counts_whatever_its_size() {
    let streams = [stream(1, Some((3840, 2160))), stream(2, Some((320, 180)))];
    let second = Choice::This(streams[1].id.clone());
    assert_eq!(
        serving(StreamUse::Live, &second, &streams),
        Some(&streams[1])
    );
    assert_eq!(serving(StreamUse::Live, &second, &streams[..1]), None);
}

#[test]
fn a_stream_goes_through_json() {
    let mut sent = stream(1, Some((1920, 1080)));
    sent.wish.codec = Some(Codec::H265);
    sent.wish.rate = Some(29.97);
    let json = serde_json::to_string(&sent).unwrap();
    assert!(json.contains(r#""codec":"h265""#), "{json}");
    assert_eq!(serde_json::from_str::<Stream>(&json).unwrap(), sent);
    let broken = json.replace("1920", "0");
    assert!(serde_json::from_str::<Stream>(&broken).is_err());
}
