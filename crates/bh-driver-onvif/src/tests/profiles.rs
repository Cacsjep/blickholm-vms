//! Our own profiles on a camera with a row of encoder configurations nobody uses, shaped like a
//! real one: they are not bound to a sensor, all have the same options, and the camera promises
//! only one encoder at a time while it runs several.

use bh_driver::{Fault, ProfileMade, ProfilesMade, WantedProfiles, WantedStream};

use super::*;

const SET: &str = "SetVideoEncoderConfiguration";

/// Token, codec, distance of key frames and how many profiles use it.
pub(super) type Row = (&'static str, &'static str, u32, u32);

const THEIRS: [Row; 3] = [
    ("default_1_h264", "H264", 32, 1),
    ("default_1_jpeg", "JPEG", 32, 1),
    ("default_1_h265", "H265", 32, 1),
];
pub(super) const OURS: Row = ("0", "H265", 25, 1);
pub(super) const FREE: [Row; 3] = [
    ("1", "H264", 32, 0),
    ("2", "H264", 32, 0),
    ("default_2_h265", "H265", 32, 0),
];

pub(super) fn configuration(tag: &str, (token, codec, gop, users): Row) -> String {
    let inside = encoder(1920, 1080, 25)
        .replace("<t:UseCount>1<", &format!("<t:UseCount>{users}<"))
        .replace("H264", codec);
    format!("<m:{tag} token=\"{token}\" GovLength=\"{gop}\">{inside}</m:{tag}>")
}

fn carrying(token: &str, name: &str, encoder: &str) -> String {
    format!(
        "<m:Profiles token=\"{token}\"><m:Name>{name}</m:Name><m:Configurations>\
         <m:VideoSource token=\"0\"><t:SourceToken>0</t:SourceToken></m:VideoSource>{encoder}\
         </m:Configurations></m:Profiles>"
    )
}

/// With `ours` as the encoder of the large profile from before.
pub(super) fn camera(port: u16, ours: &str, free: &[Row]) -> Answers {
    let video = |row| configuration("VideoEncoder", row);
    let theirs = THEIRS.map(|row| carrying(row.0, row.0, &video(row)));
    let profiles = theirs.concat() + &carrying("profile0", "Blickholm 1 large", ours);
    let rows = THEIRS.iter().chain([&OURS]).chain(free);
    let rows: String = rows
        .map(|row| configuration("Configurations", *row))
        .collect();
    let options = ["JPEG", "H264", "H265"].map(|codec| {
        format!(
            "<m:Options GovLengthRange=\"1 32767\" FrameRatesSupported=\"50 25 12.5\">\
             <t:Encoding>{codec}</t:Encoding><t:ResolutionsAvailable><t:Width>1920</t:Width>\
             <t:Height>1080</t:Height></t:ResolutionsAvailable><t:ResolutionsAvailable>\
             <t:Width>640</t:Width><t:Height>360</t:Height></t:ResolutionsAvailable></m:Options>"
        )
    });
    let mut answers = usual(port, 1);
    answers.retain(|(name, _, _)| *name != "GetProfiles");
    let instances = "<m:Info><m:Total>1</m:Total></m:Info>".to_owned();
    answers.extend([
        ("GetProfiles", "m", profiles),
        ("GetVideoEncoderInstances", "m", instances),
        ("GetVideoEncoderConfigurations", "m", rows),
        ("GetVideoEncoderConfigurationOptions", "m", options.concat()),
        ("SetVideoEncoderConfiguration", "m", String::new()),
        (
            "CreateProfile",
            "m",
            "<m:Token>profile1</m:Token>".to_owned(),
        ),
        ("AddConfiguration", "m", String::new()),
        ("DeleteProfile", "m", String::new()),
    ]);
    answers
}

/// What was asked with this call, in its order.
pub(super) fn asked(fake: &Fake, call: &str) -> Vec<String> {
    let asked = fake.asked.lock().unwrap();
    let call = format!("<q:{call}>");
    asked
        .iter()
        .filter(|one| one.contains(&call))
        .cloned()
        .collect()
}

async fn make(fake: &Fake) -> ProfilesMade {
    let at = at();
    let device = connected(fake, &at).await.device;
    let wanted = WantedProfiles {
        sensor: "sensor:0".to_owned(),
        large: WantedStream::default(),
        small: WantedStream::default(),
    };
    let making = device.settings().unwrap();
    let made = making.create_profiles(call(&at), &wanted).await.unwrap();
    // Nothing the camera's own profiles use is ever set.
    let set = asked(fake, SET);
    assert!(set.iter().all(|one| !one.contains("token=\"default_1")));
    made
}

fn created(stream: &str) -> ProfileMade {
    ProfileMade::Created {
        stream: stream.to_owned(),
    }
}

#[tokio::test]
async fn ours_from_before_is_set_right_and_the_small_one_gets_a_free_encoder() {
    let ours = configuration("VideoEncoder", OURS);
    let fake = Fake::new(|port| camera(port, &ours, &FREE)).await;
    let made = make(&fake).await;
    assert_eq!(made.large, created("profile0"));
    assert_eq!(made.small, created("profile1"));
    let set = asked(&fake, SET);
    assert_eq!(set.len(), 2);
    for (question, token, width) in [(&set[0], "0", 1920), (&set[1], "1", 640)] {
        let configuration = format!("<q:Configuration token=\"{token}\" GovLength=\"25\"");
        assert!(question.contains(&configuration), "{question}");
        assert!(question.contains("<tt:Encoding>H264<"), "{question}");
        assert!(
            question.contains(&format!("<tt:Width>{width}<")),
            "{question}"
        );
    }
    let created = asked(&fake, "CreateProfile");
    assert_eq!(created.len(), 1);
    assert!(created[0].contains("Blickholm 1 small"));
}

#[tokio::test]
async fn ours_without_an_encoder_gets_a_free_one() {
    let fake = Fake::new(|port| camera(port, "", &FREE)).await;
    assert_eq!(make(&fake).await.large, created("profile0"));
    let set = asked(&fake, SET);
    assert!(set[0].contains("token=\"1\""), "{}", set[0]);
    let added = asked(&fake, "AddConfiguration");
    let to_ours = |one: &&String| one.contains("<q:ProfileToken>profile0<");
    assert_eq!(added.iter().filter(to_ours).count(), 1);
}

#[tokio::test]
async fn without_a_profile_of_ours_theirs_is_used_and_the_reason_told() {
    let ours = configuration("VideoEncoder", OURS);
    for (free, can_create, wanted) in [
        (&[][..], true, "no free encoder configuration"),
        (&FREE[..], false, "It says no"),
    ] {
        let fake = Fake::new(|port| {
            let mut answers = camera(port, &ours, free);
            answers.retain(|(name, _, _)| can_create || *name != "CreateProfile");
            answers
        })
        .await;
        let made = make(&fake).await;
        let ProfileMade::Existing { stream, why } = &made.small else {
            panic!("{:?}", made.small);
        };
        assert_eq!(stream, "default_1_h264");
        let Fault::StreamProfileNotCreated { reason, .. } = why.fault() else {
            panic!("{why:?}");
        };
        let reason = reason.as_deref().unwrap();
        assert!(reason.contains(wanted), "{reason}");
        // What was begun is taken away again; the large one of ours stays.
        let removed = asked(&fake, "DeleteProfile");
        assert_eq!(removed.len(), usize::from(can_create));
        assert!(removed.iter().all(|one| one.contains(">profile1<")));
        assert_eq!(asked(&fake, SET).len(), 1);
    }
}

#[tokio::test]
async fn what_the_camera_makes_of_the_rate_decides_the_key_frames() {
    let sized = |tag: &str, token: &str, codec: &str, users: u32, (width, rate, gop)| {
        let inside = encoder(width, width * 9 / 16, rate)
            .replace("<t:UseCount>1<", &format!("<t:UseCount>{users}<"))
            .replace("H264", codec);
        format!("<m:{tag} token=\"{token}\" GovLength=\"{gop}\">{inside}</m:{tag}>")
    };
    let row = |token, codec, users, values| sized("Configurations", token, codec, users, values);
    // The camera counts a user of `e3` that it does not name.
    let all = row("e1", "H264", 1, (1920, 25, 50))
        + &row("e3", "H264", 1, (640, 25, 50))
        + &row("e2", "H264", 0, (640, 25, 50));
    // It takes another rate than it was asked to, so the length has to follow.
    let changed = row("e2", "H265", 1, (3840, 15, 25));
    let right = row("e2", "H265", 1, (3840, 15, 15));
    let video = |token, codec, values| sized("VideoEncoder", token, codec, 1, values);
    let theirs = carrying("p1", "Theirs", &video("e1", "H264", (1920, 25, 50)));
    let ours = video("e2", "H265", (3840, 15, 15));
    let ours = theirs.clone() + &carrying("new", "Blickholm 1 large", &ours);
    let options = "<m:Options GovLengthRange=\"1 300\" FrameRatesSupported=\"30 25\">\
                   <t:Encoding>H265</t:Encoding><t:ResolutionsAvailable><t:Width>3840</t:Width>\
                   <t:Height>2160</t:Height></t:ResolutionsAvailable></m:Options>";
    let token = |token: &str| format!("<m:Token>{token}</m:Token>");
    let fake = Fake::new(|port| {
        let mut answers = usual(port, 1);
        answers.retain(|(name, _, _)| *name != "GetProfiles");
        // While connecting, before making them, and in the middle of the large one.
        answers.extend([(); 3].map(|()| ("GetProfiles", "m", theirs.clone())));
        answers.push(("GetProfiles", "m", ours));
        let rows = [all.clone(), changed, right, all];
        answers.extend(rows.map(|rows| ("GetVideoEncoderConfigurations", "m", rows)));
        answers.extend([
            (
                "GetVideoEncoderConfigurationOptions",
                "m",
                options.to_owned(),
            ),
            (SET, "m", String::new()),
            ("CreateProfile", "m", token("new")),
            ("CreateProfile", "m", token("odd")),
            ("AddConfiguration", "m", String::new()),
            ("DeleteProfile", "m", String::new()),
        ]);
        answers
    })
    .await;
    let made = make(&fake).await;
    assert_eq!(made.large, created("new"));
    let ProfileMade::Existing { stream, why } = &made.small else {
        panic!("{:?}", made.small);
    };
    assert_eq!(stream, "p1");
    let sentence = why.to_string();
    assert!(sentence.contains("no free encoder configuration"));
    assert!(sentence.contains("Theirs as large and Theirs as small"));
    let set = asked(&fake, SET);
    assert_eq!(set.len(), 2);
    for (question, gop) in set.iter().zip([25, 15]) {
        let wanted = format!("<q:Configuration token=\"e2\" GovLength=\"{gop}\"");
        assert!(question.contains(&wanted), "{question}");
    }
    let removed = asked(&fake, "DeleteProfile");
    assert!(removed.len() == 1 && removed[0].contains("<q:Token>odd<"));
}

async fn wish(fake: &Fake, wishes: &[(&str, SettingValue)]) -> Vec<Changed> {
    let at = at();
    let device = connected(fake, &at).await.device;
    let wishes = wishes.iter().cloned();
    let wishes: Vec<(String, SettingValue)> =
        wishes.map(|(key, value)| (key.to_owned(), value)).collect();
    let settings = device.settings().unwrap();
    let changed = settings.change(call(&at), Some("profile0"), &wishes).await;
    changed.unwrap()
}

fn text(text: impl ToString) -> SettingValue {
    SettingValue::Text(text.to_string())
}

#[tokio::test]
async fn a_wish_is_compared_with_what_the_camera_offers() {
    let ours = configuration("VideoEncoder", OURS);
    let fake = Fake::new(|port| camera(port, &ours, &FREE)).await;
    let changed = wish(
        &fake,
        &[
            ("stream.size", text("800x600")),
            ("stream.rate", SettingValue::Decimal(60.0)),
            ("stream.codec", text("MPEG4")),
            ("stream.gop", SettingValue::Whole(40_000)),
            ("stream.gop", SettingValue::Whole(25)),
            ("stream.bitrate", SettingValue::Whole(2000)),
        ],
    )
    .await;
    let codecs = [Codec::Mjpeg, Codec::H264, Codec::H265].map(|codec| codec.to_string());
    let offers = [
        "1920x1080, 640x360".to_owned(),
        "50, 25, 12.5".to_owned(),
        codecs.join(", "),
        "1 to 32767".to_owned(),
    ];
    for (changed, offer) in changed.iter().zip(&offers) {
        let Changed::Failed(error) = changed else {
            panic!("{changed:?}");
        };
        assert_eq!(error.fault().code(), "driver.setting.out_of_range");
        assert_eq!(&error.api_error().values["allowed"], offer);
    }
    // It was so before, so nothing is sent and nothing starts anew.
    assert_eq!(changed[4], Changed::Done { restarts: false });
    // This camera takes it and goes on as before.
    assert_eq!(
        changed[5],
        Changed::DoneOther {
            asked: SettingValue::Whole(2000),
            got: SettingValue::Whole(4000),
            restarts: true,
        }
    );
    let set = asked(&fake, SET);
    assert_eq!(set.len(), 1);
    assert!(set[0].contains("<q:Configuration token=\"0\""));
    assert!(set[0].contains("<tt:BitrateLimit>2000<"));
}

#[tokio::test]
async fn the_codec_goes_first_and_the_answers_keep_their_order() {
    let ours = configuration("VideoEncoder", OURS);
    let fake = Fake::new(|port| camera(port, &ours, &FREE)).await;
    let wishes = [
        ("stream.size", text("640x360")),
        ("stream.codec", text(Codec::H264)),
    ];
    let changed = wish(&fake, &wishes).await;
    let set = asked(&fake, SET);
    assert_eq!(set.len(), 2);
    assert!(set[0].contains("<tt:Encoding>H264<"), "{}", set[0]);
    assert!(set[1].contains("<tt:Width>640<"), "{}", set[1]);
    for (changed, (_, wished)) in changed.iter().zip(&wishes) {
        assert!(matches!(changed, Changed::DoneOther { asked, .. } if asked == wished));
    }
}

#[tokio::test]
async fn an_encoder_both_of_ours_have_is_not_changed() {
    let ours = configuration("VideoEncoder", OURS);
    let fake = Fake::new(|port| {
        let mut answers = camera(port, &ours, &FREE);
        for (_, _, inside) in answers.iter_mut().filter(|one| one.0 == "GetProfiles") {
            *inside += &carrying("profile1", "Blickholm 1 small", &ours);
        }
        answers
    })
    .await;
    let changed = wish(&fake, &[("stream.gop", SettingValue::Whole(50))]).await;
    let [Changed::Failed(error)] = changed.as_slice() else {
        panic!("{changed:?}");
    };
    assert_eq!(error.fault().code(), "driver.setting.refused");
    assert!(error.to_string().contains("shares its encoder"));
    assert!(asked(&fake, SET).is_empty());
}
