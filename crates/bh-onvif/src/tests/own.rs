use bh_driver::{Fault, WantedStream};
use bh_media::Codec;

use super::*;
use crate::own::Own;
use crate::profile::VideoSource;

fn encoder(tag: &str, token: &str, encoding: &str, width: u32, rate: u32, gop: u32) -> String {
    let height = width * 9 / 16;
    format!(
        "<m:{tag} token=\"{token}\" GovLength=\"{gop}\"><t:Encoding>{encoding}</t:Encoding>\
         <t:Resolution><t:Width>{width}</t:Width><t:Height>{height}</t:Height></t:Resolution>\
         <t:RateControl><t:FrameRateLimit>{rate}</t:FrameRateLimit>\
         <t:BitrateLimit>4000</t:BitrateLimit></t:RateControl></m:{tag}>"
    )
}

/// One profile of the camera with the encoder `e1`, and `ours`.
fn profiles(ours: &str) -> String {
    soap(&format!(
        "<m:GetProfilesResponse><m:Profiles token=\"p1\"><m:Name>Theirs</m:Name>\
         <m:Configurations><m:VideoSource token=\"vc\"><t:SourceToken>v0</t:SourceToken>\
         </m:VideoSource>{}</m:Configurations></m:Profiles>{ours}</m:GetProfilesResponse>",
        encoder("VideoEncoder", "e1", "H264", 1920, 25, 50)
    ))
}

fn made(token: &str) -> String {
    soap(&format!(
        "<m:CreateProfileResponse><m:Token>{token}</m:Token></m:CreateProfileResponse>"
    ))
}

fn encoders(list: &str) -> String {
    soap(&format!(
        "<m:GetVideoEncoderConfigurationsResponse>{list}\
         </m:GetVideoEncoderConfigurationsResponse>"
    ))
}

fn done(name: &str) -> String {
    soap(&format!("<m:{name}Response/>"))
}

fn source() -> VideoSource {
    VideoSource {
        configuration: "vc".to_owned(),
        sensor: "v0".to_owned(),
    }
}

fn existing(own: &Own) -> &str {
    let Own::Existing { profile, why } = own else {
        panic!("{own:?}");
    };
    assert_eq!(profile.as_ref().unwrap().token, "p1");
    match &why.fault {
        Fault::StreamProfileNotCreated {
            reason,
            large,
            small,
        } => {
            assert_eq!((large.as_str(), small.as_str()), ("Theirs", "Theirs"));
            reason.as_deref().unwrap()
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_free_encoder_is_set_and_read_back() {
    let options = soap(
        "<m:GetVideoEncoderConfigurationOptionsResponse><m:Options GovLengthRange=\"1 300\" \
         FrameRatesSupported=\"30 25\"><t:Encoding>H265</t:Encoding><t:ResolutionsAvailable>\
         <t:Width>3840</t:Width><t:Height>2160</t:Height></t:ResolutionsAvailable></m:Options>\
         </m:GetVideoEncoderConfigurationOptionsResponse>",
    );
    // The camera counts a user of `e3` that it does not name.
    let used = encoder("Configurations", "e3", "H264", 640, 25, 50);
    let used = used.replace("<t:Encoding>", "<t:UseCount>1</t:UseCount><t:Encoding>");
    let all = encoder("Configurations", "e1", "H264", 1920, 25, 50)
        + &used
        + &encoder("Configurations", "e2", "H264", 640, 25, 50);
    let ours = format!(
        "<m:Profiles token=\"new\"><m:Name>Blickholm 1 large</m:Name><m:Configurations>{}\
         </m:Configurations></m:Profiles>",
        encoder("VideoEncoder", "e2", "H265", 3840, 15, 15)
    );
    // It takes another rate than it was asked to, so the length has to follow.
    let changed = encoder("Configurations", "e2", "H265", 3840, 15, 25);
    let right = encoder("Configurations", "e2", "H265", 3840, 15, 15);
    let set = || done("SetVideoEncoderConfiguration");
    let mut steps = open_camera();
    steps.extend([
        ("GetProfiles", profiles("")),
        ("<q:Token>vc</q:Token>", made("new")),
        ("GetProfiles", profiles("")),
        ("<q:ProfileToken>new<", encoders(&all)),
        ("<q:ConfigurationToken>e2<", options),
        ("<q:Configuration token=\"e2\" GovLength=\"25\"", set()),
        ("<q:Token>e2</q:Token>", done("AddConfiguration")),
        ("<q:ConfigurationToken>e2<", encoders(&changed)),
        ("<q:Configuration token=\"e2\" GovLength=\"15\"", set()),
        ("<q:ConfigurationToken>e2<", encoders(&right)),
        ("Blickholm 1 small", made("odd")),
        ("GetProfiles", profiles(&ours)),
        ("<q:ProfileToken>odd<", encoders(&all)),
        ("<q:Token>odd</q:Token>", done("DeleteProfile")),
    ]);
    let fake = fake(steps).await;
    let camera = fake.connect().await;
    let wanted = WantedStream::default();
    let own = camera
        .own_profiles(&source(), 1, &wanted, &wanted)
        .await
        .unwrap();
    let Own::Made(large) = &own.large else {
        panic!("{:?}", own.large);
    };
    assert_eq!(
        (large.token.as_str(), large.name.as_str()),
        ("new", "Blickholm 1 large")
    );
    let encoder = large.encoder.as_ref().unwrap();
    assert_eq!((encoder.codec, encoder.gop), (Some(Codec::H265), Some(15)));
    assert!(existing(&own.small).contains("no free encoder configuration"));
    fake.asked().await;
}
