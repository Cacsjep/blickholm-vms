//! Metadata and sound of a camera with many metadata configurations, shaped like a real one.

use bh_driver::Session;

use super::profiles::{FREE, OURS, asked, camera, configuration};
use super::*;

const METADATA: &str = "GetMetadataConfigurations";
const SWITCH: &str = "SetMetadataConfiguration";
const MORE: Script = Script {
    more_tracks: true,
    ..Script::USUAL
};

/// The first `used` of 16 are in the first profile of the camera, or counted as if.
fn many(port: u16, rtsp: u16, used: usize) -> Answers {
    let mut answers = camera(port, &configuration("VideoEncoder", OURS), &FREE);
    answers.retain(|(name, _, _)| *name != "GetStreamUri");
    let rows = (0..16).map(|row| {
        let count = u8::from(row < used);
        format!(
            "<m:Configurations token=\"{row}\"><t:Name>user{row}</t:Name><t:UseCount>{count}\
             </t:UseCount><t:Multicast><t:Port>0</t:Port></t:Multicast></m:Configurations>"
        )
    });
    let uri = format!("<m:Uri>rtsp://198.51.100.1:{rtsp}/a</m:Uri>");
    let analytics = "<m:Configurations token=\"a0\"/>".to_owned();
    answers.extend([
        (METADATA, "m", rows.collect()),
        ("GetAnalyticsConfigurations", "m", analytics),
        ("GetStreamUri", "m", uri),
    ]);
    for (_, _, inside) in answers.iter_mut().filter(|one| one.0 == "GetProfiles") {
        let carries = "<m:Metadata token=\"0\"/></m:Configurations>";
        *inside = inside.replacen("</m:Configurations>", carries, 1);
    }
    answers
}

async fn open(fake: &Fake, part: &str) -> Result<Box<dyn Session>, DriverError> {
    let at = at();
    let device = connected(fake, &at).await.device;
    let sink = Arc::new(Collector::default());
    let to: Arc<dyn Sink> = sink.clone();
    let ready = device.prepare(call(&at), part, &[Transport::Tcp], to);
    let mut session = ready.await?;
    session.start(call(&at)).await?;
    let arriving = async {
        while sink.frames.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(LONG, arriving).await.unwrap();
    let codec = sink.frames.lock().unwrap()[0].codec();
    assert_eq!(codec, Codec::OnvifMetadata);
    Ok(session)
}

#[tokio::test]
async fn metadata_comes_from_a_profile_of_ours_with_a_free_configuration() {
    let video = bh_rtsp::testing::camera::Camera::new(MORE).await;
    let fake = Fake::new(|port| {
        let mut answers = many(port, video.port, 1);
        // It takes no analytics, and no profile without an encoder.
        answers.push((SWITCH, NO, String::new()));
        answers.push((SWITCH, "m", String::new()));
        answers.insert(0, ("GetStreamUri", NO, String::new()));
        answers
    })
    .await;
    open(&fake, "metadata:0").await.unwrap();
    let made = asked(&fake, "CreateProfile");
    assert!(made.len() == 1 && made[0].contains("Blickholm 1 metadata"));
    let set = asked(&fake, SWITCH);
    assert_eq!(set.len(), 2);
    for (set, analytics) in set.iter().zip([true, false]) {
        assert!(set.contains("<q:Configuration token=\"1\"><tt:Name>user1<"));
        let switched = format!("<tt:Events/><tt:Analytics>{analytics}</tt:Analytics>");
        assert!(set.contains(&switched), "{set}");
        assert!(set.contains("<tt:Multicast><tt:Port>0</tt:Port></tt:Multicast>"));
    }
    let added = asked(&fake, "AddConfiguration");
    let parts = [
        ("Metadata", "1"),
        ("Analytics", "a0"),
        ("VideoEncoder", "1"),
    ];
    assert_eq!(added.len(), parts.len());
    for (added, (kind, token)) in added.iter().zip(parts) {
        let part = format!("<q:Type>{kind}</q:Type><q:Token>{token}</q:Token>");
        assert!(
            added.contains(&part) && added.contains(">profile1<"),
            "{added}"
        );
    }
}

#[tokio::test]
async fn without_a_free_configuration_nothing_is_changed() {
    let video = bh_rtsp::testing::camera::Camera::new(MORE).await;
    let fake = Fake::new(|port| many(port, video.port, 16)).await;
    open(&fake, "metadata:0").await.unwrap();
    let address = asked(&fake, "GetStreamUri");
    assert!(address[0].contains("<q:ProfileToken>default_1_h264<"));
    for call in ["CreateProfile", SWITCH, "AddConfiguration"] {
        assert!(asked(&fake, call).is_empty(), "{call}");
    }
}

#[tokio::test]
async fn what_is_missing_is_named_beside_what_is_there() {
    let ours = configuration("VideoEncoder", OURS);
    let fake = Fake::new(|port| camera(port, &ours, &FREE)).await;
    for (part, wanted) in [
        ("metadata:0", "Blickholm 1 metadata"),
        ("microphone:0", "one with sound of microphone:0"),
    ] {
        let error = open(&fake, part).await.err().unwrap();
        assert_eq!(error.fault().code(), "driver.stream.profile_missing");
        let sentence = error.to_string();
        assert!(sentence.contains(wanted), "{sentence}");
        assert!(sentence.contains("default_1_h264 (VideoSource + VideoEncoder)"));
    }
}

#[tokio::test]
async fn parts_say_their_sensor_and_how_they_are_sent() {
    let fake = Fake::new(|port| {
        let mut answers = many(port, 1, 1);
        let source = "<m:Configurations token=\"s\"><t:SourceToken>m</t:SourceToken>\
                      </m:Configurations>";
        answers.push(("GetAudioSourceConfigurations", "m", source.to_owned()));
        for (_, _, inside) in answers.iter_mut().filter(|one| one.0 == "GetProfiles") {
            let sound = "<m:AudioSource token=\"s\"><t:SourceToken>m</t:SourceToken>\
                         </m:AudioSource><m:AudioEncoder token=\"e\"><t:Encoding>PCMU</t:Encoding>\
                         <t:SampleRate>8</t:SampleRate></m:AudioEncoder><m:Metadata ";
            *inside = inside.replace("<m:Metadata ", sound);
        }
        answers
    })
    .await;
    let at = at();
    let device = connected(&fake, &at).await.device;
    let found = device.describe(call(&at)).await.unwrap();
    let [microphone] = found.microphones.as_slice() else {
        panic!("{:?}", found.microphones);
    };
    assert_eq!(
        (microphone.key.as_str(), microphone.name.as_str()),
        ("microphone:m", "Microphone")
    );
    assert_eq!(
        (microphone.codec, microphone.sample_rate),
        (Some(Codec::G711U), Some(8000))
    );
    let [metadata] = found.metadata.as_slice() else {
        panic!("{:?}", found.metadata);
    };
    assert_eq!(
        (metadata.key.as_str(), metadata.name.as_str()),
        ("metadata:0", "Metadata")
    );
    for part in [microphone, metadata] {
        assert_eq!(part.sensor.as_deref(), Some("sensor:0"));
    }
}
