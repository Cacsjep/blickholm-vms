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
        kind: StreamKind::Video,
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

fn camera(number: u8, codec: Codec, offers: (i64, i64)) -> Stream {
    let mut stream = stream(number, Some(offers));
    stream.profile = Profile::Camera;
    stream.offer.codec = Some(codec);
    stream
}

const LARGE: &str = "Blickholm 1 large";
const SMALL: &str = "Blickholm 1 small";

fn ours(number: u8, name: &str, codec: Codec, offers: (i64, i64)) -> Stream {
    Stream {
        name: DisplayName::parse(name).unwrap(),
        profile: Profile::Ours,
        ..camera(number, codec, offers)
    }
}

/// What the camera of the tests had before: 1 is large and 2 is small.
fn theirs() -> [Stream; 2] {
    [
        camera(1, Codec::H264, (1920, 1080)),
        camera(2, Codec::H264, (640, 360)),
    ]
}

/// Recording and live take `large`, live small and analysis take `small`.
fn assert_served(streams: &[Stream], large: &str, small: &str) {
    for (wanted, name) in [
        (StreamUse::Recording, large),
        (StreamUse::Live, large),
        (StreamUse::LiveSmall, small),
        (StreamUse::Analysis, small),
    ] {
        assert_eq!(automatic(wanted, streams), Some(name), "{wanted:?}");
    }
}

#[test]
fn both_of_ours_serve_whatever_their_sizes() {
    let [one, two] = theirs();
    let large = ours(3, LARGE, Codec::H265, (1280, 720));
    let small = ours(4, SMALL, Codec::H264, (1280, 720));
    assert_served(&[one, two, small, large], LARGE, SMALL);
}

#[test]
fn ours_serve_their_role_whatever_they_are_called() {
    let [one, two] = theirs();
    let mut large = ours(3, "Gate", Codec::H265, (1280, 720));
    large.offer.role = Some(StreamRole::Large);
    // The role counts more than what the name says.
    let mut small = ours(4, "Yard large", Codec::H264, (320, 180));
    small.offer.role = Some(StreamRole::Small);
    assert_served(&[one, two, small, large], "Gate", "Yard large");
}

#[test]
fn only_our_large_one_leaves_the_small_uses_to_the_camera() {
    let [one, two] = theirs();
    let large = ours(3, LARGE, Codec::H265, (1280, 720));
    assert_served(&[one.clone(), two, large.clone()], LARGE, "Stream 2");
    // The smallest that is enough can be our large one.
    assert_served(&[one, large], LARGE, LARGE);
}

#[test]
fn only_our_small_one_leaves_recording_and_live_to_the_camera() {
    let [one, two] = theirs();
    let small = ours(3, SMALL, Codec::H264, (320, 180));
    assert_served(&[one, two, small.clone()], "Stream 1", SMALL);
    assert_served(&[small], SMALL, SMALL);
}

#[test]
fn ours_that_we_cannot_handle_do_not_count() {
    let [one, two] = theirs();
    let large = ours(3, LARGE, Codec::Mjpeg, (1280, 720));
    let small = ours(4, SMALL, Codec::Mjpeg, (640, 360));
    assert_served(&[one, two, large, small], "Stream 1", "Stream 2");
}

#[test]
fn a_profile_of_the_camera_named_like_ours_is_not_ours() {
    let [one, two] = theirs();
    let mut named = ours(3, LARGE, Codec::H264, (1280, 720));
    named.profile = Profile::Camera;
    named.offer.role = Some(StreamRole::Large);
    assert_served(&[one, two, named], "Stream 1", "Stream 2");
}

#[test]
fn without_ours_h264_comes_first_and_jpeg_never() {
    let full = (1920, 1080);
    let mut streams = vec![
        camera(1, Codec::Mjpeg, full),
        camera(2, Codec::H265, full),
        camera(3, Codec::H264, full),
    ];
    for left in ["Stream 3", "Stream 2"] {
        assert_served(&streams, left, left);
        streams.pop();
    }
    for wanted in [StreamUse::Recording, StreamUse::Analysis] {
        assert_eq!(automatic(wanted, &streams), None, "{wanted:?}");
    }
}

/// A stream of the camera that is not video.
pub(crate) fn beside(number: u8, kind: StreamKind, codec: Codec) -> Stream {
    let mut stream = stream(number, None);
    (stream.kind, stream.profile) = (kind, Profile::Camera);
    stream.offer.codec = Some(codec);
    stream
}

#[test]
fn only_video_serves_a_use() {
    let sound = beside(1, StreamKind::Sound, Codec::G711U);
    let metadata = beside(2, StreamKind::Metadata, Codec::OnvifMetadata);
    let video = camera(3, Codec::H264, (320, 180));
    let mut streams = vec![sound.clone(), metadata, video];
    assert_served(&streams, "Stream 3", "Stream 3");
    let chosen = Choice::This(sound.id);
    assert_eq!(serving(StreamUse::Live, &chosen, &streams), None);
    streams.pop();
    assert_eq!(automatic(StreamUse::Live, &streams), None);
}

#[test]
fn only_video_has_wishes() {
    let wish = StreamWish {
        rate: Some(10.0),
        ..StreamWish::default()
    };
    let mut video = stream(1, None);
    video.wish = wish;
    assert_eq!(video.check_wish(), Ok(()));
    video.wish.codec = Some(Codec::Aac);
    assert_eq!(video.check_wish(), Err(ModelError::WishNotVideo));
    for (kind, codec) in [
        (StreamKind::Sound, Codec::Aac),
        (StreamKind::Metadata, Codec::OnvifMetadata),
    ] {
        let mut other = beside(2, kind, codec);
        other.always_runs = true;
        assert_eq!(other.check_wish(), Ok(()));
        other.wish = wish;
        assert_eq!(other.check_wish(), Err(ModelError::WishNotVideo));
    }
}

#[test]
fn the_kind_and_the_offer_of_sound_go_through_json() {
    let mut sound = beside(1, StreamKind::Sound, Codec::G711U);
    (sound.offer.sample_rate, sound.offer.channels) = (Some(8000), Some(1));
    let json = serde_json::to_string(&sound).unwrap();
    for part in [
        r#""kind":"sound""#,
        r#""codec":"g711u""#,
        r#""sample_rate":8000,"channels":1"#,
    ] {
        assert!(json.contains(part), "{json}");
    }
    assert_eq!(serde_json::from_str::<Stream>(&json).unwrap(), sound);
    let names = [Codec::Aac, Codec::Opus, Codec::G711A, Codec::OnvifMetadata];
    assert_eq!(
        serde_json::to_string(&names).unwrap(),
        r#"["aac","opus","g711a","onvif_metadata"]"#
    );

    // One that was stored before there were kinds, and nothing new in what it offers.
    let video = serde_json::to_string(&stream(1, None)).unwrap();
    assert!(!video.contains("sample_rate"), "{video}");
    assert!(!video.contains("role"), "{video}");
    let before = video.replace(r#""kind":"video","#, "");
    assert_ne!(before, video);
    let read = serde_json::from_str::<Stream>(&before).unwrap();
    assert_eq!(read.kind, StreamKind::Video);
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
    sent.offer.role = Some(StreamRole::Small);
    let json = serde_json::to_string(&sent).unwrap();
    assert!(json.contains(r#""codec":"h265""#), "{json}");
    assert!(json.contains(r#""role":"small""#), "{json}");
    assert_eq!(serde_json::from_str::<Stream>(&json).unwrap(), sent);
    let broken = json.replace("1920", "0");
    assert!(serde_json::from_str::<Stream>(&broken).is_err());
}
