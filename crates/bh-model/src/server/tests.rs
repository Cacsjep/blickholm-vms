use super::*;

fn fingerprint(pair: &str) -> Fingerprint {
    Fingerprint::parse(&pair.repeat(32)).unwrap()
}

fn site() -> SiteId {
    SiteId::parse("7c9e6679-7425-40de-944b-e07fc1f90ae7").unwrap()
}

fn server(state: RegistrationState) -> Server {
    Server {
        id: ServerId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap(),
        name: DisplayName::parse("Hall 1").unwrap(),
        host_name: HostName::parse("rec.vms.example").unwrap(),
        role: RecordingRole::Failover,
        address: "192.0.2.10:8443".to_owned(),
        version: "0.1.0".to_owned(),
        fingerprint: fingerprint("ab"),
        state,
        site: (state == RegistrationState::Accepted).then(site),
    }
}

#[test]
fn a_server_goes_through_json() {
    for state in [RegistrationState::Pending, RegistrationState::Accepted] {
        let kept = server(state);
        let json = serde_json::to_string(&kept).unwrap();
        assert!(json.contains(r#""name":"Hall 1","host_name":"rec.vms.example""#));
        assert_eq!(serde_json::from_str::<Server>(&json).unwrap(), kept);
        let broken = json.replace("192.0.2.10:8443", "192.0.2.10");
        assert!(serde_json::from_str::<Server>(&broken).is_err());
    }
}

#[test]
fn only_an_accepted_server_with_its_own_certificate_connects() {
    let own = fingerprint("ab");
    let other = fingerprint("cd");
    let accepted = server(RegistrationState::Accepted);
    assert_eq!(may_connect(&accepted, &own), Ok(()));
    assert_eq!(
        may_connect(&accepted, &other),
        Err(Refusal::OtherCertificate)
    );
    let pending = server(RegistrationState::Pending);
    let rejected = server(RegistrationState::Rejected);
    for presented in [&own, &other] {
        assert_eq!(
            may_connect(&pending, presented),
            Err(Refusal::NotAcceptedYet)
        );
        assert_eq!(may_connect(&rejected, presented), Err(Refusal::Rejected));
    }
}

#[test]
fn decisions_move_between_the_states_and_set_the_site() {
    use RegistrationState::{Accepted, Pending, Rejected};

    let accept = || Decision::Accept { site: site() };
    for (before, decision, after) in [
        (Pending, accept(), Accepted),
        (Pending, Decision::Reject, Rejected),
        (Rejected, accept(), Accepted),
        (Accepted, Decision::Reject, Rejected),
    ] {
        assert_eq!(server(before).decided(decision), Ok(server(after)));
    }
    for (state, decision) in [(Accepted, accept()), (Rejected, Decision::Reject)] {
        assert_eq!(
            server(state).decided(decision),
            Err(ModelError::AlreadyInState { state })
        );
    }
}

#[test]
fn a_refusal_is_written_in_snake_case() {
    let json = serde_json::to_string(&Refusal::NotAcceptedYet).unwrap();
    assert_eq!(json, "\"not_accepted_yet\"");
    let json = serde_json::to_string(&Refusal::OtherCertificate).unwrap();
    assert_eq!(json, "\"other_certificate\"");
}
