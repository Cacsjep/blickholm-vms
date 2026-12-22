//! What a registration becomes and why a server is turned away: plain functions over the types of
//! `bh-model`, without the database.

use std::net::IpAddr;

use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::ServerId;
use bh_model::registration::{
    Refusal, Registration, RegistrationRequest, RegistrationState, may_connect,
};

const MAX_VERSION: usize = 64;

/// `bh-model` takes any text as the version, and a stranger chooses it.
pub(super) fn check_version(version: &str) -> Result<(), ApiError> {
    let valid =
        (1..=MAX_VERSION).contains(&version.len()) && version.chars().all(|c| c.is_ascii_graphic());
    if valid {
        return Ok(());
    }
    let given: String = version.chars().take(MAX_VERSION).collect();
    let sentence = format!(
        "{given:?} is not a version: it must be 1 to {MAX_VERSION} letters, digits or signs \
         without spaces."
    );
    Err(ApiError::new("registration.version_invalid", sentence).with("given", given))
}

/// The address to store for a server: the IPv4 address its request came from, with the port it
/// says it listens on. What it says about its own host does not count.
pub(super) fn seen_address(from: Option<IpAddr>, reported: &str) -> Result<String, ApiError> {
    match from.map(|address| address.to_canonical()) {
        Some(IpAddr::V4(address)) => {
            // `bh-model` has checked that there is a port, and checks the result again.
            let port = reported.rsplit_once(':').map_or("", |(_, port)| port);
            Ok(format!("{address}:{port}"))
        }
        other => {
            let from = other.map_or_else(|| "this computer".to_owned(), |ip| ip.to_string());
            let sentence = format!(
                "The registration came from {from}, which is not an IPv4 address, and recording \
                 servers are reached by IPv4 only: enter the IPv4 address of the management \
                 server in the tray app of the recording server."
            );
            Err(ApiError::new("registration.not_ipv4", sentence).with("from", from))
        }
    }
}

pub(super) fn created(
    id: ServerId,
    shown: &Fingerprint,
    request: &RegistrationRequest,
) -> Registration {
    Registration {
        id,
        name: request.name().clone(),
        role: request.role(),
        address: request.address().to_owned(),
        version: request.version().to_owned(),
        fingerprint: shown.clone(),
        state: RegistrationState::Pending,
    }
}

/// What a known server says about itself counts; id, certificate and state are not its to change.
pub(super) fn updated(known: &Registration, request: &RegistrationRequest) -> Registration {
    Registration {
        state: known.state,
        ..created(known.id.clone(), &known.fingerprint, request)
    }
}

pub(super) fn count_pending(all: &[Registration]) -> usize {
    all.iter()
        .filter(|one| one.state == RegistrationState::Pending)
        .count()
}

/// Lets an accepted server through. `known` is what is stored for the certificate it showed.
pub(super) fn admit(
    known: Option<Registration>,
    shown: &Fingerprint,
) -> Result<Registration, ApiError> {
    let Some(known) = known else {
        return Err(not_accepted(
            "unknown",
            "has not asked to join this management server: enter the address of the management \
             server in the tray app of the recording server",
        ));
    };
    let reason = match may_connect(&known, shown) {
        Ok(()) => return Ok(known),
        Err(Refusal::NotAcceptedYet) => {
            "is not accepted yet: accept it in the page of the management server"
        }
        Err(Refusal::Rejected) => {
            "was refused by an administrator: accept it in the page of the management server if \
             it belongs to the system"
        }
        Err(Refusal::OtherCertificate) => {
            "showed another certificate than the one that was accepted: remove its registration \
             in the page of the management server and accept it anew"
        }
    };
    Err(not_accepted(state_text(known.state), reason))
}

fn not_accepted(state: &str, reason: &str) -> ApiError {
    let sentence = format!("This recording server {reason}.");
    ApiError::new("registration.not_accepted", sentence).with("state", state)
}

pub(super) fn unknown() -> ApiError {
    ApiError::new(
        "registration.unknown",
        "No recording server with this certificate has asked to join: enter the address of the \
         management server in the tray app of the recording server.",
    )
}

pub(super) fn not_found(id: &ServerId) -> ApiError {
    let sentence = format!(
        "There is no registration with the id {}, perhaps because it was removed in the \
         meantime: load the list again.",
        id.as_str()
    );
    ApiError::new("registration.not_found", sentence).with("id", id.as_str())
}

pub(super) fn too_many(limit: usize) -> ApiError {
    let sentence = format!(
        "{limit} recording servers already wait to be accepted, and no more are taken: accept, \
         refuse or remove some of them in the page of the management server, then ask again."
    );
    ApiError::new("registration.too_many_pending", sentence).with("limit", limit.to_string())
}

pub(super) fn state_text(state: RegistrationState) -> &'static str {
    match state {
        RegistrationState::Pending => "pending",
        RegistrationState::Accepted => "accepted",
        RegistrationState::Rejected => "rejected",
    }
}

#[cfg(test)]
mod tests {
    use bh_model::error::is_code;
    use bh_model::service::{HostName, RecordingRole};

    use super::*;

    fn fingerprint(pair: &str) -> Fingerprint {
        Fingerprint::parse(&pair.repeat(32)).unwrap()
    }

    fn id() -> ServerId {
        ServerId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap()
    }

    fn request(name: &str, role: RecordingRole, version: &str) -> RegistrationRequest {
        RegistrationRequest::new(
            HostName::parse(name).unwrap(),
            role,
            "192.0.2.7:7444".to_owned(),
            version.to_owned(),
        )
        .unwrap()
    }

    fn registration(state: RegistrationState) -> Registration {
        Registration {
            id: id(),
            name: HostName::parse("rec-01.vms.example").unwrap(),
            role: RecordingRole::Active,
            address: "192.0.2.7:7444".to_owned(),
            version: "0.1.0".to_owned(),
            fingerprint: fingerprint("ab"),
            state,
        }
    }

    #[test]
    fn the_address_is_where_the_request_came_from_with_the_reported_port() {
        let seen = |from: &str, reported| seen_address(Some(from.parse().unwrap()), reported);
        for (from, reported) in [
            ("192.0.2.7", "198.51.100.1:7444"),
            ("192.0.2.7", "rec-01:7444"),
            ("192.0.2.7", "[2001:db8::1]:7444"),
            ("::ffff:192.0.2.7", "192.0.2.7:7444"),
        ] {
            let expected = Ok("192.0.2.7:7444".to_owned());
            assert_eq!(seen(from, reported), expected, "{from} {reported}");
        }
        let refusal = seen("2001:db8::1", "192.0.2.7:7444").unwrap_err();
        assert_eq!(refusal.code, "registration.not_ipv4");
        assert_eq!(refusal.values["from"], "2001:db8::1");
        assert!(seen_address(None, "192.0.2.7:7444").is_err());
    }

    #[test]
    fn a_new_registration_is_pending_with_the_certificate_that_was_shown() {
        let request = request("rec-01.vms.example", RecordingRole::Active, "0.1.0");
        assert_eq!(
            created(id(), &fingerprint("ab"), &request),
            registration(RegistrationState::Pending)
        );
    }

    #[test]
    fn asking_again_never_changes_id_certificate_or_state() {
        for state in [
            RegistrationState::Pending,
            RegistrationState::Accepted,
            RegistrationState::Rejected,
        ] {
            let known = registration(state);
            let same = request("rec-01.vms.example", RecordingRole::Active, "0.1.0");
            assert_eq!(updated(&known, &same), known);
            let other = request("rec-02.vms.example", RecordingRole::Failover, "0.2.0");
            let expected = Registration {
                name: other.name().clone(),
                role: RecordingRole::Failover,
                version: "0.2.0".to_owned(),
                ..known.clone()
            };
            assert_eq!(updated(&known, &other), expected);
        }
    }

    #[test]
    fn only_an_accepted_server_is_admitted() {
        let shown = fingerprint("ab");
        let good = registration(RegistrationState::Accepted);
        assert_eq!(admit(Some(good.clone()), &shown), Ok(good.clone()));
        let cases = [
            (None, "unknown"),
            (Some(registration(RegistrationState::Pending)), "pending"),
            (Some(registration(RegistrationState::Rejected)), "rejected"),
        ];
        for (known, state) in cases {
            let refusal = admit(known, &shown).unwrap_err();
            assert_eq!(refusal.code, "registration.not_accepted");
            assert_eq!(refusal.values["state"], state);
        }
        assert!(admit(Some(good), &fingerprint("cd")).is_err());
    }

    #[test]
    fn only_pending_ones_count_against_the_limit() {
        let all = [
            registration(RegistrationState::Pending),
            registration(RegistrationState::Accepted),
            registration(RegistrationState::Rejected),
            registration(RegistrationState::Pending),
        ];
        assert_eq!(count_pending(&all), 2);
    }

    #[test]
    fn a_version_is_short_and_plain() {
        let (longest, too_long) = ("9".repeat(64), "9".repeat(65));
        for good in ["1", "0.1.0-rc.1+build", &longest] {
            assert_eq!(check_version(good), Ok(()), "{good}");
        }
        for bad in ["", "1 2", "1\n2", "1\0", &too_long] {
            let refusal = check_version(bad).unwrap_err();
            assert_eq!(refusal.code, "registration.version_invalid");
        }
    }

    #[test]
    fn every_refusal_is_a_code_and_a_sentence_that_says_what_to_do() {
        let shown = fingerprint("ab");
        let refusals = [
            unknown(),
            not_found(&id()),
            too_many(3),
            check_version("").unwrap_err(),
            seen_address(None, "192.0.2.7:7444").unwrap_err(),
            admit(None, &shown).unwrap_err(),
            admit(Some(registration(RegistrationState::Pending)), &shown).unwrap_err(),
            admit(Some(registration(RegistrationState::Rejected)), &shown).unwrap_err(),
        ];
        for refusal in refusals {
            let text = &refusal.error;
            assert!(is_code(&refusal.code), "{}", refusal.code);
            assert!(text.ends_with('.') && text.contains(": "), "{text}");
            assert!(!text.contains("  "), "{text}");
        }
    }
}
