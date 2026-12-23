use bh_driver::Transport;

use super::*;
use crate::fault::{SoapFault, meaning};
use crate::read::{Opened, nothing, open};
use crate::soap::{Purpose, Question, Service};

fn read_fault(text: &str) -> SoapFault {
    match open(text.as_bytes(), DEVICE, "X", nothing) {
        Ok(Opened::Fault(fault)) => fault,
        other => panic!("{other:?}"),
    }
}

fn code(subcode: &str, service: Service, purpose: Purpose) -> &'static str {
    let question = Question::new(service, "Ask", String::new()).about(purpose);
    meaning(&read_fault(&fault_body(subcode, "No")), &question).code()
}

#[test]
fn each_subcode_has_its_code() {
    let profile = || "p".to_owned();
    let stream = || Purpose::Stream {
        profile: profile(),
        transport: Transport::Udp,
    };
    let setting = || Purpose::Setting {
        setting: "stream.encoder",
        value: "H264".to_owned(),
    };
    for (subcode, service, purpose, wanted) in [
        (
            "ter:ActionNotSupported",
            Service::Events,
            Purpose::Read,
            "function.missing",
        ),
        (
            "ter:UnknownAction",
            Service::Media2,
            Purpose::KeyFrame { profile: profile() },
            "stream.key_frame_unsupported",
        ),
        (
            "ter:NoProfile",
            Service::Media2,
            stream(),
            "stream.profile_missing",
        ),
        (
            "ter:NoProfile",
            Service::Media1,
            Purpose::Profile(profile()),
            "stream.profile_missing",
        ),
        (
            "ter:InvalidStreamSetup",
            Service::Media2,
            stream(),
            "stream.transport_refused",
        ),
        (
            "ter:ConfigModify",
            Service::Media2,
            setting(),
            "setting.refused",
        ),
        (
            "ter:OperationProhibited",
            Service::Media2,
            setting(),
            "setting.refused",
        ),
        (
            "ter:OperationProhibited",
            Service::Device,
            Purpose::Read,
            "device.fault",
        ),
        (
            "ter:OutofMemory",
            Service::Device,
            Purpose::Read,
            "device.busy",
        ),
        (
            "ter:CriticalError",
            Service::Device,
            Purpose::Read,
            "device.fault",
        ),
        ("ter:Strange", Service::Device, Purpose::Read, "unexpected"),
        // The name alone is not enough: this one is of another namespace.
        (
            "E:CriticalError",
            Service::Device,
            Purpose::Read,
            "unexpected",
        ),
    ] {
        assert_eq!(code(subcode, service, purpose), format!("driver.{wanted}"));
    }
}

#[test]
fn refusals_are_seen_whatever_the_prefix() {
    assert!(read_fault(&fault_body("ter:NotAuthorized", "x")).is_refusal());
    assert!(read_fault(&fault_body("undeclared:NotAuthorized", "x")).is_refusal());
    assert!(!read_fault(&fault_body("E:NotAuthorized", "x")).is_refusal());
}

#[test]
fn a_fault_of_the_old_soap_is_read() {
    let fault = read_fault(
        "<s:Envelope xmlns:s='http://schemas.xmlsoap.org/soap/envelope/'><s:Body><s:Fault>\
         <faultcode>s:Client</faultcode><faultstring> Not now </faultstring></s:Fault>\
         </s:Body></s:Envelope>",
    );
    assert_eq!(fault.reason.as_deref(), Some("Not now"));
    assert_eq!(fault.codes.len(), 1);
    assert_eq!(fault.said(), "Not now");
}

#[tokio::test]
async fn a_fault_counts_before_its_status_and_loses_the_login() {
    let body = fault_body("ter:CriticalError", PASSWORD);
    let mut steps = open_camera();
    steps.push(("GetScopes", http("200 OK", "", &body)));
    let fake = fake(steps).await;
    let camera = fake.connect().await;
    let failure = camera.scopes().await.unwrap_err();
    assert_eq!(failure.fault.code(), "driver.device.fault");
    assert!(failure.detail.contains("CriticalError"));
    assert!(!format!("{failure:?} {failure}").contains(PASSWORD));
    fake.asked().await;
}

#[tokio::test]
async fn hostile_answers_are_not_understood() {
    let deep = "<a>".repeat(10_000) + &"</a>".repeat(10_000);
    let attributes: String = (0..100_000).map(|n| format!(" a{n}=''")).collect();
    for body in [
        envelope(&format!(
            "<d:GetScopesResponse>{deep}</d:GetScopesResponse>"
        )),
        envelope(&format!("<d:GetScopesResponse{attributes}/>")),
        format!(
            "<!DOCTYPE x [<!ENTITY a 'b'>]>{}",
            envelope("<d:GetScopesResponse/>")
        ),
        envelope("<undeclared:GetScopesResponse/>"),
        envelope("<d:GetScopesResponse>"),
        String::new(),
    ] {
        let mut steps = open_camera();
        steps.push(("GetScopes", http("200 OK", "", &body)));
        let fake = fake(steps).await;
        let camera = fake.connect().await;
        let failure = camera.scopes().await.unwrap_err();
        assert_eq!(failure.fault.code(), "driver.answer.not_understood");
        fake.asked().await;
    }
}
