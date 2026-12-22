//! Outputs and settings.

use super::*;

const OPTIONS: &str = "<m:Options GovLengthRange=\"1 100\" FrameRatesSupported=\"25 12 6\">\
                   <t:Encoding>H264</t:Encoding><t:QualityRange><t:Min>1</t:Min><t:Max>9</t:Max>\
                   </t:QualityRange><t:ResolutionsAvailable><t:Width>1920</t:Width>\
                   <t:Height>1080</t:Height></t:ResolutionsAvailable><t:BitrateRange>\
                   <t:Min>100</t:Min><t:Max>9000</t:Max></t:BitrateRange></m:Options>";

#[tokio::test]
async fn a_pulse_ends_even_when_its_call_is_dropped() {
    let fake = Fake::new(|port| usual(port, 1)).await;
    let at = at();
    let device = connected(&fake, &at).await.device;
    let outputs = device.outputs().unwrap();
    let odd = outputs.set(call(&at), "output:9", OutputChange::On).await;
    assert_eq!(code(odd), "driver.action.refused");

    let short = OutputChange::Pulse(Duration::from_millis(1));
    outputs.set(call(&at), "output:r1", short).await.unwrap();
    assert_eq!(fake.count(">active<"), 1);
    assert_eq!(fake.count(">inactive<"), 1);

    let long = OutputChange::Pulse(Duration::from_secs(60));
    let pulse = outputs.set(call(&at), "output:r1", long);
    assert!(timeout(Duration::from_millis(500), pulse).await.is_err());
    let ended = async {
        while fake.count(">inactive<") < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(LONG, ended).await.unwrap();
}

#[tokio::test]
async fn a_changed_setting_is_read_back() {
    let configuration = |rate| {
        format!(
            "<m:Configurations token=\"e-p1\" GovLength=\"25\">{}</m:Configurations>",
            encoder(1920, 1080, rate)
        )
    };
    let fake = Fake::new(|port| {
        let mut answers = usual(port, 1);
        let get = "GetVideoEncoderConfigurations";
        // It is told 12 and takes 10.
        answers.push((get, "m", configuration(25)));
        answers.push((get, "m", configuration(10)));
        answers.push((
            "GetVideoEncoderConfigurationOptions",
            "m",
            OPTIONS.to_owned(),
        ));
        answers.push(("SetVideoEncoderConfiguration", "m", String::new()));
        answers
    })
    .await;
    let at = at();
    let device = connected(&fake, &at).await.device;
    let settings = device.settings().unwrap();
    let changes = [
        ("stream.gop".to_owned(), SettingValue::Whole(101)),
        ("stream.odd".to_owned(), SettingValue::Whole(1)),
        ("stream.rate".to_owned(), SettingValue::Decimal(12.0)),
    ];
    let changed = settings.change(call(&at), Some("p1"), &changes).await;
    let changed = changed.unwrap();
    let code = |changed: &Changed| match changed {
        Changed::Failed(error) => error.fault().code(),
        _ => "ok",
    };
    assert_eq!(code(&changed[0]), "driver.setting.out_of_range");
    assert_eq!(code(&changed[1]), "driver.setting.refused");
    assert_eq!(
        changed[2],
        Changed::DoneOther {
            asked: SettingValue::Decimal(12.0),
            got: SettingValue::Decimal(10.0),
            restarts: true,
        }
    );
    // What is refused here never reaches the camera.
    assert_eq!(fake.count("<q:SetVideoEncoderConfiguration>"), 1);
    // The device itself has none.
    assert_eq!(settings.read(call(&at), None).await.unwrap(), []);
}

#[tokio::test]
async fn a_stream_of_ours_that_shares_an_encoder_is_not_changed() {
    let fake = Fake::new(|port| {
        let mut answers = usual(port, 1);
        for (name, _, inside) in &mut answers {
            if *name == "GetProfiles" {
                *inside = inside.replace("e-p2", "e-p1");
            }
        }
        let configuration = format!(
            "<m:Configurations token=\"e-p1\" GovLength=\"25\">{}</m:Configurations>",
            encoder(1920, 1080, 25)
        );
        answers.push(("GetVideoEncoderConfigurations", "m", configuration));
        let ask = "GetVideoEncoderConfigurationOptions";
        answers.push((ask, "m", OPTIONS.to_owned()));
        answers
    })
    .await;
    let at = at();
    let device = connected(&fake, &at).await.device;
    let changes = [("stream.rate".to_owned(), SettingValue::Decimal(12.0))];
    let settings = device.settings().unwrap();
    let changed = settings.change(call(&at), Some("p2"), &changes).await;
    let changed = changed.unwrap().remove(0);
    let Changed::Failed(error) = &changed else {
        panic!("{changed:?}");
    };
    assert_eq!(error.fault().code(), "driver.setting.refused");
    assert_eq!(fake.count("<q:SetVideoEncoderConfiguration>"), 0);
}
