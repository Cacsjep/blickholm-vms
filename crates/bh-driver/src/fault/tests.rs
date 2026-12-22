use std::collections::BTreeSet;

use bh_model::error::is_code;

use super::*;

fn at() -> At {
    At {
        server: "rec-1".to_owned(),
        driver: "onvif".to_owned(),
        address: "192.0.2.20".to_owned(),
        device: None,
        log: "bh-recording.log".to_owned(),
    }
}

fn every_warning() -> Vec<Warning> {
    let text = || "x".to_owned();
    vec![
        Warning::OpenPassword { user: text() },
        Warning::OpenControl { reason: text() },
        Warning::OpenVideo { reason: text() },
        Warning::KeyFramesFar {
            stream: text(),
            seconds: 10,
        },
    ]
}

/// The `{names}` of a sentence.
fn names(template: &str) -> Vec<&str> {
    template
        .split('{')
        .skip(1)
        .map(|part| part.split_once('}').unwrap().0)
        .collect()
}

/// Released codes: a line here is never changed and never removed.
const CODES: [&str; 59] = [
    "driver.net.unreachable",
    "driver.net.name_unknown",
    "driver.net.port_closed",
    "driver.net.lost",
    "driver.timeout.connect",
    "driver.timeout.tls",
    "driver.timeout.sign_in",
    "driver.timeout.read",
    "driver.timeout.stream_start",
    "driver.timeout.first_frame",
    "driver.tls.required",
    "driver.tls.too_old",
    "driver.tls.changed",
    "driver.tls.lost",
    "driver.tls.refused",
    "driver.protocol.other",
    "driver.protocol.off",
    "driver.device.other",
    "driver.device.not_set_up",
    "driver.device.busy",
    "driver.device.sessions_full",
    "driver.device.fault",
    "driver.device.licence",
    "driver.auth.missing",
    "driver.auth.wrong_password",
    "driver.auth.locked",
    "driver.auth.clock",
    "driver.auth.method",
    "driver.auth.weaker",
    "driver.auth.right_missing",
    "driver.firmware.too_old",
    "driver.function.missing",
    "driver.stream.profile_missing",
    "driver.stream.profile_not_created",
    "driver.stream.ready_lost",
    "driver.stream.ready_limit",
    "driver.stream.key_frame_unsupported",
    "driver.stream.address_wrong",
    "driver.stream.codec_unsupported",
    "driver.stream.size_unsupported",
    "driver.stream.encoders_full",
    "driver.stream.transport_refused",
    "driver.stream.udp_blocked",
    "driver.stream.stopped",
    "driver.stream.ended",
    "driver.stream.no_key_frame",
    "driver.stream.damaged",
    "driver.setting.refused",
    "driver.setting.out_of_range",
    "driver.setting.conflict",
    "driver.action.refused",
    "driver.events.full",
    "driver.events.lost",
    "driver.recordings.no_card",
    "driver.discover.blocked",
    "driver.answer.not_understood",
    "driver.missing",
    "driver.internal",
    "driver.unexpected",
];

#[test]
fn the_codes_are_the_released_ones() {
    let codes: Vec<&str> = Fault::every().iter().map(Fault::code).collect();
    assert_eq!(codes, CODES);
    let warnings = every_warning();
    let all: BTreeSet<&str> = codes
        .into_iter()
        .chain(warnings.iter().map(Warning::code))
        .collect();
    assert_eq!(all.len(), CODES.len() + warnings.len());
    assert!(all.into_iter().all(is_code));
}

#[test]
fn every_code_has_a_whole_sentence_with_its_values() {
    let faults = Fault::every().into_iter().map(|fault| {
        let template = fault.template();
        let answer = DriverError::new(fault, Step::Find, &at()).api_error();
        assert_eq!(answer.values["step"], "find");
        (template, answer)
    });
    let warnings = every_warning()
        .into_iter()
        .map(|warning| (warning.template(), warning.api_error(&at())));
    for (template, answer) in faults.chain(warnings) {
        let text = &answer.error;
        assert!(text.ends_with('.') && text.len() > 20, "{text}");
        for wrong in ["{", "}", "  ", "\n", "\u{2014}", "not known"] {
            assert!(!text.contains(wrong), "{wrong:?} in {text}");
        }
        for name in names(template) {
            assert!(answer.values.contains_key(name), "{name}: {text}");
        }
        assert_eq!(answer.values["address"], "192.0.2.20");
        assert_eq!(answer.values["device"], "not known");
    }
}

#[test]
fn every_value_of_a_fault_is_in_its_sentence() {
    for fault in Fault::every() {
        let named = names(fault.template());
        for (name, _) in fault.values() {
            assert!(named.contains(&name), "{name} in {}", fault.code());
        }
    }
}

#[test]
fn a_sentence_reads_as_the_design_says() {
    let fault = Fault::Internal {
        r#where: "describe".to_owned(),
    };
    let broken = DriverError::new(fault, Step::ReadDevice, &at());
    assert_eq!(
        broken.to_string(),
        "The driver onvif failed (describe). This is not the device's fault. Send us the log \
         (bh-recording.log)."
    );
    assert_eq!(broken.fault().again(), Again::QuickThenSlow);
    let lost = DriverError::new(Fault::NetLost { reason: None }, Step::InUse, &at());
    assert_eq!(
        lost.to_string(),
        "The device closed the connection: not known."
    );
    assert!(!lost.api_error().values.contains_key("server"));
}

#[test]
fn a_lost_encryption_waits_like_another_certificate() {
    let again = |code: &str| {
        let every = Fault::every();
        let fault = every.iter().find(|fault| fault.code() == code);
        fault.unwrap().again()
    };
    assert_eq!(again("driver.tls.changed"), Again::Slow);
    assert_eq!(again("driver.tls.lost"), Again::Slow);
}

#[test]
fn the_detail_is_for_the_log_only() {
    let raw = format!("401\nAuthorization: Digest abc\n{}", "x".repeat(10_000));
    let error = DriverError::new(Fault::AuthMissing, Step::SignIn, &at()).with_detail(&raw);
    assert!(error.detail().starts_with("401"));
    assert!(!error.detail().contains("abc"));
    assert!(error.detail().chars().count() <= MAX_DETAIL_CHARS + 3);
    assert!(!error.api_error().error.contains("401"));
}
