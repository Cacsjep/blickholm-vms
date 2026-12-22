use std::time::Duration;

use bh_driver::{Fault, SignIn, Transport};

use super::*;
use crate::fault::Failure;

async fn refused(steps: Vec<(&'static str, String)>) -> (Failure, Vec<String>) {
    let fake = fake(steps).await;
    let failure = Camera::connect(&fake.target()).await.unwrap_err();
    (failure, fake.asked().await)
}

fn wants_digest() -> String {
    http("401 Unauthorized", DIGEST, "")
}

#[tokio::test]
async fn an_old_camera_gets_the_token_by_its_own_clock() {
    let capabilities = soap(
        "<d:GetCapabilitiesResponse><d:Capabilities>\
         <t:Device><t:XAddr>http://198.51.100.9/onvif/device_service</t:XAddr></t:Device>\
         <t:Media><t:XAddr>http://198.51.100.9/media</t:XAddr></t:Media>\
         </d:Capabilities></d:GetCapabilitiesResponse>",
    );
    let address = soap(
        "<o:GetStreamUriResponse><o:MediaUri><t:Uri>rtsp://root:pw@198.51.100.9:8554/s?a=1&amp;b=2\
         </t:Uri></o:MediaUri></o:GetStreamUriResponse>",
    );
    let inside = soap(
        "<o:GetStreamUriResponse><o:MediaUri><t:Uri>https://198.51.100.9/s?a=1</t:Uri>\
         </o:MediaUri></o:GetStreamUriResponse>",
    );
    let fake = fake(vec![
        ("GetSystemDateAndTime", clock("10:11:12")),
        (
            "GetDeviceInformation",
            fault("400 Bad Request", "ter:NotAuthorized"),
        ),
        ("wsse:UsernameToken", information()),
        (
            "GetServices",
            fault("500 Internal Server Error", "ter:ActionNotSupported"),
        ),
        ("GetCapabilities", capabilities),
        ("POST /media ", address),
        ("<tt:Protocol>HTTP</tt:Protocol>", inside),
    ])
    .await;
    let camera = fake.connect().await;
    assert_eq!(camera.sign_in(), SignIn::OnvifToken);
    assert_eq!(camera.information().model.as_deref(), Some("C1"));
    assert_eq!(
        camera.stream_address("p", Transport::Tcp).await.unwrap(),
        "rtsp://127.0.0.1:8554/s?a=1&b=2"
    );
    assert_eq!(
        camera.stream_address("p", Transport::Https).await.unwrap(),
        "rtsp://127.0.0.1/s?a=1"
    );

    let asked = fake.asked().await;
    assert!(!asked[1].contains("Security"));
    assert!(asked[2].contains("<wsu:Created>2020-02-29T10:1"));
    for question in &asked {
        assert!(!question.contains(PASSWORD));
        assert!(!question.contains("Authorization"));
    }
}

#[tokio::test]
async fn digest_goes_on_with_a_new_number() {
    let scopes = soap(
        "<d:GetScopesResponse><d:Scopes><t:ScopeDef>Fixed</t:ScopeDef>\
         <t:ScopeItem>onvif://www.onvif.org/name/Front%20door</t:ScopeItem></d:Scopes>\
         <d:Scopes><t:ScopeItem>onvif://www.onvif.org/Profile/T</t:ScopeItem></d:Scopes>\
         </d:GetScopesResponse>",
    );
    let fake = fake(vec![
        ("GetSystemDateAndTime", clock("10:11:12")),
        ("GetDeviceInformation", wants_digest()),
        ("nonce=\"one\"", information()),
        ("nc=00000002", services()),
        (
            "nc=00000003",
            http("401 Unauthorized", &DIGEST.replace("one", "two"), ""),
        ),
        ("nonce=\"two\"", scopes),
    ])
    .await;
    let camera = fake.connect().await;
    assert_eq!(camera.sign_in(), SignIn::Digest);
    let scopes = camera.scopes().await.unwrap();
    assert_eq!(scopes.name.as_deref(), Some("Front door"));
    assert_eq!(scopes.profiles, ["T"]);
    for question in fake.asked().await {
        assert!(!question.contains(PASSWORD));
        assert!(!question.contains("UsernameToken"));
    }
}

#[tokio::test]
async fn a_wrong_password_is_sent_once() {
    let (failure, asked) = refused(vec![
        ("GetSystemDateAndTime", clock("10:11:12")),
        ("GetDeviceInformation", wants_digest()),
        ("Authorization: Digest", wants_digest()),
    ])
    .await;
    assert_eq!(failure.fault.code(), "driver.auth.wrong_password");
    assert_eq!(asked.len(), 3);
    assert!(!format!("{failure:?}").contains(PASSWORD));
}

#[tokio::test]
async fn a_refused_token_is_sent_again_only_when_the_clock_moved() {
    let no = || fault("400 Bad Request", "ter:NotAuthorized");
    let (failure, _) = refused(vec![
        ("GetSystemDateAndTime", clock("10:11:12")),
        ("GetDeviceInformation", no()),
        ("UsernameToken", no()),
        ("GetSystemDateAndTime", clock("10:11:12")),
    ])
    .await;
    assert_eq!(failure.fault.code(), "driver.auth.wrong_password");

    let (failure, asked) = refused(vec![
        ("GetSystemDateAndTime", clock("10:11:12")),
        ("GetDeviceInformation", no()),
        ("UsernameToken", no()),
        ("GetSystemDateAndTime", clock("23:00:00")),
        ("UsernameToken", no()),
    ])
    .await;
    assert_eq!(failure.fault.code(), "driver.auth.wrong_password");
    assert!(asked[4].contains("<wsu:Created>2020-02-29T23:00:0"));
}

#[tokio::test]
async fn a_right_is_missing_only_after_a_success() {
    let mut steps = vec![
        ("GetSystemDateAndTime", clock("10:11:12")),
        ("GetDeviceInformation", wants_digest()),
        ("nonce=\"one\"", information()),
        ("GetServices", services()),
    ];
    let no = || {
        http(
            "401 Unauthorized",
            DIGEST,
            &fault_body("ter:NotAuthorized", "No"),
        )
    };
    steps.extend([
        ("SetSynchronizationPoint", no()),
        ("SetSynchronizationPoint", no()),
    ]);
    let fake = fake(steps).await;
    let camera = fake.connect().await;
    let failure = camera.key_frame("p").await.unwrap_err();
    assert_eq!(
        failure.fault,
        Fault::AuthRightMissing {
            user: Some("vms".to_owned()),
            asked: "SetSynchronizationPoint".to_owned(),
            right: Some("Operator".to_owned()),
        }
    );
    fake.asked().await;
}

#[tokio::test]
async fn a_weaker_way_than_before_sends_nothing() {
    let no_token = soap(
        "<d:GetServiceCapabilitiesResponse><d:Capabilities>\
         <d:Security UsernameToken=\"false\"/></d:Capabilities>\
         </d:GetServiceCapabilitiesResponse>",
    );
    let fake = fake(vec![
        ("GetSystemDateAndTime", clock("10:11:12")),
        (
            "GetDeviceInformation",
            http(
                "401 Unauthorized",
                "WWW-Authenticate: Basic realm=\"cam\"\r\n",
                "",
            ),
        ),
        ("GetServiceCapabilities", no_token),
    ])
    .await;
    let mut target = fake.target();
    target.before = Some(SignIn::Digest);
    let failure = Camera::connect(&target).await.unwrap_err();
    assert_eq!(
        failure.fault,
        Fault::AuthWeaker {
            before: SignIn::Digest,
            now: SignIn::Basic,
        }
    );
    for question in fake.asked().await {
        assert!(!question.contains("Authorization"));
    }
}

#[tokio::test]
async fn whoever_is_no_camera_is_told_apart() {
    for (answer, code) in [
        (
            http("404 Not Found", "", "<html>x</html>"),
            "driver.protocol.other",
        ),
        (http("200 OK", "", "Welcome"), "driver.protocol.other"),
        (
            "RTSP/1.0 400 Bad\r\n\r\n".to_owned(),
            "driver.protocol.other",
        ),
        (
            http("301 Moved", "Location: https://192.0.2.1/\r\n", ""),
            "driver.tls.required",
        ),
        (http("503 Busy", "", ""), "driver.device.busy"),
        (String::new(), "driver.net.lost"),
    ] {
        let (failure, _) = refused(vec![("GetSystemDateAndTime", answer)]).await;
        assert_eq!(failure.fault.code(), code);
    }
}

#[tokio::test]
async fn a_camera_without_a_login_of_ours_asks_for_one() {
    let fake = fake(vec![
        ("GetSystemDateAndTime", http("401 Unauthorized", DIGEST, "")),
        ("GetDeviceInformation", wants_digest()),
    ])
    .await;
    let mut target = fake.target();
    target.login = None;
    let failure = Camera::connect(&target).await.unwrap_err();
    assert_eq!(failure.fault, Fault::AuthMissing);
    fake.asked().await;
}

#[tokio::test]
async fn a_host_that_is_none_is_not_asked() {
    for host in ["", "a b", "a\r\nX: y", "192.0.2.1/x"] {
        let target = Target {
            host: host.to_owned(),
            port: None,
            login: None,
            certificate: None,
            encrypted: false,
            before: None,
        };
        let asked = timeout(Duration::from_secs(1), Camera::connect(&target));
        let failure = asked.await.unwrap().unwrap_err();
        assert_eq!(failure.fault.code(), "driver.net.name_unknown");
    }
}
