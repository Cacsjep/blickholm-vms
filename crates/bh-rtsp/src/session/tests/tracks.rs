//! Sound and metadata, each in a session of its own.

use bh_media::FrameKind;

use super::*;

async fn ready_track(
    script: Script,
    kind: TrackKind,
    transport: Transport,
) -> (Session, Arc<Collector>, Camera) {
    let camera = Camera::new(script).await;
    let mut target = target(camera.port);
    target.transport = transport;
    let described = connect(target).await.unwrap();
    let mut tracks = described.tracks().iter();
    let track = tracks.find(|track| track.kind == kind).cloned().unwrap();
    let sink = Arc::new(Collector::default());
    let to = Arc::clone(&sink);
    let session = described.prepare(&track, to).await.unwrap();
    (session, sink, camera)
}

const MORE: Script = Script {
    more_tracks: true,
    ..Script::USUAL
};

#[tokio::test]
async fn sound_and_metadata_are_frames_of_their_own_kind() {
    let kinds = [
        (TrackKind::Sound, FrameKind::Sound),
        (TrackKind::Metadata, FrameKind::Metadata),
    ];
    for transport in [Transport::Udp, Transport::Tcp] {
        for (track, kind) in kinds {
            let (mut session, sink, _camera) = ready_track(MORE, track, transport).await;
            session.start(LONG).await.unwrap();
            until(|| sink.starts().len() > 2).await;
            let frames = sink.frames.lock().unwrap().clone();
            assert!(frames.iter().all(|frame| frame.kind() == kind));
            assert!(frames.iter().all(|frame| frame.is_key_frame()));
            if kind == FrameKind::Metadata {
                let document = "<tt:MetadataStream><tt:Event/></tt:MetadataStream>";
                assert_eq!(frames[1].payload(), document.as_bytes());
            }
            assert_eq!(session.transport().transport, transport);
        }
    }
}

#[tokio::test]
async fn metadata_may_be_silent() {
    let script = Script {
        sends: Sends::Nothing,
        ..MORE
    };
    let kind = TrackKind::Metadata;
    let (mut session, sink, _camera) = ready_track(script, kind, Transport::Tcp).await;
    session.start(LONG).await.unwrap();
    sleep(SHORT).await;
    assert_eq!(sink.ended_with(), None);
    session.pause().await.unwrap();
}

#[tokio::test]
async fn the_video_is_found_among_the_others() {
    let camera = Camera::new(MORE).await;
    let described = connect(target(camera.port)).await.unwrap();
    assert_eq!(described.tracks().len(), 3);
    assert_eq!(described.video().unwrap().kind, TrackKind::Video);
}
