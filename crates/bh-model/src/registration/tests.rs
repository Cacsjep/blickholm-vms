use super::*;

fn name() -> HostName {
    HostName::parse("rec.vms.example").unwrap()
}

fn request(address: &str) -> Result<RegistrationRequest, ModelError> {
    RegistrationRequest::new(
        name(),
        RecordingRole::Active,
        address.to_owned(),
        "0.1.0".to_owned(),
    )
}

#[test]
fn accepts_names_and_ip_literals_with_a_port() {
    let good = [
        "rec.vms.example:8443",
        "192.0.2.10:1",
        "198.51.100.7:65535",
        "[2001:db8::1]:8443",
        "[::1]:80",
    ];
    for address in good {
        assert_eq!(request(address).unwrap().address(), address);
    }
}

#[test]
fn refuses_an_address_without_a_port() {
    for address in ["", "rec.vms.example", "[2001:db8::1]", "[2001:db8::1]8443"] {
        let given = address.to_owned();
        assert_eq!(request(address), Err(ModelError::BadAddress { given }));
    }
}

#[test]
fn refuses_a_bad_host() {
    let bad = [
        ":8443",
        "-rec:8443",
        "rec vms:8443",
        "https://vms.example:8443",
        "user@vms.example:8443",
        // IPv6 without brackets.
        "2001:db8::1:8443",
        "[]:8443",
        "[192.0.2.10]:8443",
        "[vms.example]:8443",
    ];
    for address in bad {
        let given = address.to_owned();
        assert_eq!(request(address), Err(ModelError::BadAddressHost { given }));
    }
}

#[test]
fn refuses_a_bad_port() {
    for port in ["", "0", "65536", "+80", "-1", "8o", "000080", "80/x"] {
        let address = format!("vms.example:{port}");
        assert_eq!(
            request(&address),
            Err(ModelError::BadPort {
                given: address.clone()
            })
        );
    }
}

#[test]
fn request_goes_through_json() {
    let sent = request("192.0.2.10:8443").unwrap();
    let json = serde_json::to_string(&sent).unwrap();
    assert_eq!(
        json,
        r#"{"name":"rec.vms.example","role":"active","address":"192.0.2.10:8443","version":"0.1.0"}"#
    );
    let back = serde_json::from_str::<RegistrationRequest>(&json).unwrap();
    assert_eq!(back, sent);
    assert_eq!(back.name(), &name());
    assert_eq!(back.role(), RecordingRole::Active);
    assert_eq!(back.version(), "0.1.0");
}

#[test]
fn reading_a_request_applies_the_rules() {
    let bad = [
        r#"{"name":"rec","role":"active","address":"vms.example","version":"1"}"#,
        r#"{"name":"rec","role":"active","address":"vms.example:0","version":"1"}"#,
        r#"{"name":"-rec","role":"active","address":"vms.example:1","version":"1"}"#,
        r#"{"name":"rec","role":"spare","address":"vms.example:1","version":"1"}"#,
        r#"{"name":"rec","role":"active","version":"1"}"#,
    ];
    for json in bad {
        let read = serde_json::from_str::<RegistrationRequest>(json);
        assert!(read.is_err(), "{json}");
    }
}

#[test]
fn a_state_is_written_in_snake_case() {
    let state = serde_json::from_str::<RegistrationState>("\"rejected\"").unwrap();
    assert_eq!(state, RegistrationState::Rejected);
    assert_eq!(serde_json::to_string(&state).unwrap(), "\"rejected\"");
}
