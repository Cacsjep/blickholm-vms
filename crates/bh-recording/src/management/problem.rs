//! What goes wrong with the management server, as code, values and sentence, and the health part
//! of the link.

use bh_http::ClientError;
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::registration::Registration;
use bh_node::{Activity, Health};
use bh_tls::TlsError;

use super::{Link, LinkState, Target};

/// The name of the health part and of the background work.
pub(super) const PART: &str = "management";

fn not_set() -> ApiError {
    ApiError::new(
        "management.not_set",
        "This recording server does not belong to a management server yet: enter the address of \
         the management server in the tray app of this recording server.",
    )
}

pub(super) fn address_not_ipv4(given: &str) -> ApiError {
    let given: String = given.chars().take(100).collect();
    ApiError::new(
        "management.address_not_ipv4",
        format!(
            "{given:?} is not an IPv4 address with a port, and servers are not addressed by \
             name: enter the IPv4 address and the port of the management server in the tray app \
             of this recording server, such as 192.0.2.10:7443."
        ),
    )
    .with("given", given)
}

pub(super) fn refused(target: &Target, registration: &Registration) -> ApiError {
    let (address, name) = (&target.address, registration.name.as_str());
    ApiError::new(
        "management.refused",
        format!(
            "The management server {address} rejected this recording server, because somebody \
             decided so there: accept {name} in the tray app on the management server, or forget \
             this management server here."
        ),
    )
    .with("address", address)
    .with("name", name)
}

/// Another certificate than the remembered one, for the health part and for a change that was not
/// confirmed.
pub(super) fn other_certificate(target: &Target, shown: &Fingerprint) -> ApiError {
    let Target {
        address,
        fingerprint: expected,
    } = target;
    ApiError::new(
        "management.other_certificate",
        format!(
            "{address} shows the certificate {shown}, but {expected} is remembered for the \
             management server: either its certificate was exchanged, or another computer answers \
             at this address. Compare the certificate in the tray app on the management server. \
             When it is the right one, enter the address here again and confirm the replacement; \
             otherwise do not trust this server."
        ),
    )
    .with("address", address)
    .with("expected", expected.to_string())
    .with("shown", shown.to_string())
}

/// Another address than the remembered one, without a confirmation.
pub(super) fn other_address(current: &Target, wanted: &str) -> ApiError {
    let address = &current.address;
    ApiError::new(
        "management.other_address",
        format!(
            "This recording server belongs to the management server {address} already: confirm \
             that {wanted} replaces it, or forget {address} first."
        ),
    )
    .with("address", address)
    .with("wanted", wanted)
}

/// Something answered, but no management server.
pub(super) fn not_management(address: &str, reason: &str) -> ApiError {
    ApiError::new(
        "management.not_a_management_server",
        format!(
            "What answers at {address} is not a Blickholm management server ({reason}): check \
             the address and the port, which is 7443 unless it was changed."
        ),
    )
    .with("address", address)
    .with("reason", reason)
}

/// Why the first contact brought nothing.
pub(super) fn contact(address: &str, failure: &ClientError) -> ApiError {
    match failure {
        ClientError::BadAnswer { reason, .. } => {
            let reason = format!("its answer was not understood: {}", bh_log::scrub(reason));
            not_management(address, &reason)
        }
        ClientError::Refused { status, .. } => {
            not_management(address, &format!("it answered with status {status}"))
        }
        ClientError::TooLarge { .. } => not_management(address, "its answer was too large"),
        other => other.api_error().with("address", address),
    }
}

/// What a failed registration means for the link.
pub(super) fn failed(target: &Target, failure: &ClientError) -> (LinkState, ApiError) {
    match failure {
        ClientError::Tls { error, .. } => {
            if let TlsError::OtherCertificate { shown, .. } = &**error {
                let why = other_certificate(target, shown);
                return (LinkState::OtherCertificate, why);
            }
        }
        // Passed on as it came it would read as if this server had, say, no database.
        ClientError::Refused { status, error } => {
            let address = &target.address;
            let reason = bh_log::scrub(&error.error);
            let sentence = format!(
                "The management server {address} answered, but could not take the registration \
                 (status {status}): {reason} This recording server asks again by itself."
            );
            let why = ApiError::new("management.answered_with_error", sentence)
                .with("address", address)
                .with("status", status.to_string())
                .with("cause", &error.code)
                .with("reason", reason);
            return (LinkState::Unreachable, why);
        }
        _ => {}
    }
    let why = failure.api_error().with("address", &target.address);
    (LinkState::Unreachable, why)
}

/// Says in the health of the service how the link is. The health logs each change.
pub(super) fn report(health: &Health, link: &Link) {
    let address = link
        .target
        .as_ref()
        .map_or("", |target| target.address.as_str());
    match link.state {
        LinkState::None => health.failed(PART, not_set()),
        LinkState::Contacting => {
            let sentence = format!("Contacting the management server {address}.");
            let what = Activity::new("management.contacting", sentence).with("address", address);
            health.working(PART, what);
        }
        LinkState::Pending => {
            let name = link
                .registration
                .as_ref()
                .map_or("this recording server", |known| known.name.as_str());
            let sentence = format!(
                "The management server {address} knows this recording server and waits for \
                 somebody to accept it: open the tray app on the management server and accept \
                 {name}."
            );
            let what = Activity::new("management.waiting", sentence)
                .with("address", address)
                .with("name", name);
            health.working(PART, what);
        }
        LinkState::Accepted => health.ok(PART),
        LinkState::Refused | LinkState::Unreachable | LinkState::OtherCertificate => {
            if let Some(why) = &link.why {
                health.failed(PART, why.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bh_model::error::is_code;
    use bh_model::registration::RegistrationState;

    use super::super::testing::{fingerprint, registration, target, unreachable};
    use super::*;

    #[test]
    fn every_problem_has_a_code_and_a_sentence_that_says_what_to_do() {
        let every = [
            not_set(),
            address_not_ipv4("vms.example:7443"),
            refused(&target(), &registration(RegistrationState::Rejected)),
            other_certificate(&target(), &fingerprint("cd")),
            other_address(&target(), "192.0.2.11:7443"),
            not_management("192.0.2.10:7443", "it is a recording server"),
        ];
        for problem in every {
            assert!(is_code(&problem.code), "{problem:?}");
            assert!(problem.error.ends_with('.'), "{problem:?}");
            assert!(problem.error.contains(':'), "{problem:?}");
            assert!(!problem.error.contains("  "), "{problem:?}");
        }
    }

    #[test]
    fn an_error_of_the_management_server_is_told_as_its_own() {
        let failure = ClientError::Refused {
            status: 503,
            error: ApiError::new("database.unreachable", "The database does not answer."),
        };
        let (state, why) = failed(&target(), &failure);
        assert_eq!(state, LinkState::Unreachable);
        assert_eq!(why.code, "management.answered_with_error");
        assert_eq!(why.values["cause"], "database.unreachable");
        assert_eq!(why.values["status"], "503");
        assert!(why.error.contains("The database does not answer."));
    }

    #[test]
    fn a_failed_contact_keeps_its_cause() {
        let why = contact("192.0.2.10:7443", &unreachable());
        assert_eq!(why.code, "client.unreachable");
        assert_eq!(why.values["address"], "192.0.2.10:7443");
        assert!(why.error.contains("refused by the test"), "{}", why.error);

        let page = ClientError::Refused {
            status: 404,
            error: ApiError::new("", "it gave no reason."),
        };
        let why = contact("192.0.2.10:80", &page);
        assert_eq!(why.code, "management.not_a_management_server");
        assert!(why.error.contains("404"), "{}", why.error);
    }
}
