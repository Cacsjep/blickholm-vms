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

/// One profile of the camera with the encoder `e1`.
fn profiles() -> String {
    soap(&format!(
        "<m:GetProfilesResponse><m:Profiles token=\"p1\"><m:Name>Theirs</m:Name>\
         <m:Configurations><m:VideoSource token=\"vc\"><t:SourceToken>v0</t:SourceToken>\
         </m:VideoSource>{}</m:Configurations></m:Profiles></m:GetProfilesResponse>",
        encoder("VideoEncoder", "e1", "H264", 1920, 25, 50)
    ))
}

fn instances(total: u32) -> String {
    soap(&format!(
        "<m:GetVideoEncoderInstancesResponse><m:Info><m:Total>{total}</m:Total></m:Info>\
         </m:GetVideoEncoderInstancesResponse>"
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
async fn without_a_free_encoder_the_existing_one_stays_untouched() {
    let theirs = || encoders(&encoder("Configurations", "e1", "H264", 1920, 25, 50));
    let mut steps = open_camera();
    steps.extend([
        ("GetProfiles", profiles()),
        ("GetVideoEncoderInstances", instances(3)),
        ("Blickholm 1 large", made("new")),
        ("GetVideoEncoderConfigurations", theirs()),
        ("<q:Token>new</q:Token>", done("DeleteProfile")),
        (
            "CreateProfile",
            fault("400 Bad Request", "ter:MaxNVTProfiles"),
        ),
    ]);
    let fake = fake(steps).await;
    let camera = fake.connect().await;
    let wanted = WantedStream::default();
    let own = camera
        .own_profiles(&source(), 1, &wanted, &wanted)
        .await
        .unwrap();
    assert!(existing(&own.large).contains("no video encoder is free"));
    assert_eq!(existing(&own.small), "It says no");
    for question in fake.asked().await {
        assert!(!question.contains("SetVideoEncoderConfiguration"));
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
    let both = encoder("Configurations", "e1", "H264", 1920, 25, 50)
        + &encoder("Configurations", "e2", "H264", 640, 25, 50);
    // It takes another rate than it was asked to, so the length has to follow.
    let changed = encoder("Configurations", "e2", "H265", 3840, 15, 25);
    let right = encoder("Configurations", "e2", "H265", 3840, 15, 15);
    let set = || done("SetVideoEncoderConfiguration");
    let mut steps = open_camera();
    steps.extend([
        ("GetProfiles", profiles()),
        ("GetVideoEncoderInstances", instances(1)),
        ("<q:Token>vc</q:Token>", made("new")),
        ("<q:ProfileToken>new<", encoders(&both)),
        ("<q:ConfigurationToken>e2<", options),
        ("<q:Configuration token=\"e2\" GovLength=\"25\"", set()),
        ("<q:Token>e2</q:Token>", done("AddConfiguration")),
        ("<q:ConfigurationToken>e2<", encoders(&changed)),
        ("<q:Configuration token=\"e2\" GovLength=\"15\"", set()),
        ("<q:ConfigurationToken>e2<", encoders(&right)),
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
    assert!(existing(&own.small).contains("one encoder"));
    fake.asked().await;
}
