//! Opens the web page of the management server in the browser of the person: for the button in the
//! window, and for `--open-web`, which does only this.

use bh_http::{LocalClient, LocalName};
use bh_model::error::ApiError;
use bh_model::service::ServiceKind;
use bh_node::{PartState, Status, service_name};
use tokio::runtime::Builder;

use crate::protocol::{Refusal, blocking, unreachable};
use crate::system;

/// Asks the service for its port and opens the page there.
pub(crate) async fn open(service: ServiceKind, client: &LocalClient) -> Result<(), Refusal> {
    if service != ServiceKind::Management {
        return Err(Refusal::new(
            404,
            ApiError::new(
                "tray.no_page_yet",
                "A recording server has no web page: open the one of its management server.",
            ),
        ));
    }
    let status: Status = client
        .get_json("/local/status")
        .await
        .map_err(|error| unreachable(&error))?;
    let address = address(&status)?;
    blocking(move || {
        system::open_address(&address).map_err(|error| {
            let sentence = format!(
                "The web page could not be opened ({error}): enter {address} in a browser."
            );
            let error = ApiError::new("tray.page_not_opened", sentence)
                .with("address", address)
                .with("reason", error.to_string());
            Refusal::new(500, error)
        })
    })
    .await?
}

/// The same for a process that does nothing else.
pub(crate) fn open_and_end(service: ServiceKind) -> Result<(), Refusal> {
    let runtime = Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| {
            let sentence = format!("The program could not start ({error}): try again.");
            Refusal::new(500, ApiError::new("tray.internal", sentence))
        })?;
    let client = LocalClient::new(LocalName::for_service(service_name(service)));
    runtime.block_on(open(service, &client))
}

/// Where the page is, by IPv4 address as every server is addressed, or why the service could not
/// open its port.
fn address(status: &Status) -> Result<String, Refusal> {
    let refused = status.parts.iter().find_map(|part| match &part.state {
        PartState::Failed { why } if part.name == "listener" => Some(why.clone()),
        _ => None,
    });
    match refused {
        Some(why) => Err(Refusal::new(503, why)),
        None => Ok(format!("https://127.0.0.1:{}/", status.port)),
    }
}

#[cfg(test)]
mod tests {
    use bh_model::service::{HostName, ServiceInfo};
    use bh_node::Part;

    use super::*;

    fn status(name: &str, state: PartState) -> Status {
        let host = HostName::parse("vms.example").unwrap();
        let version = "1".to_owned();
        Status {
            info: ServiceInfo::new(ServiceKind::Management, None, host, version).unwrap(),
            running_since: 1,
            port: 8443,
            restart_needed: false,
            parts: vec![Part {
                name: name.to_owned(),
                since: 7,
                state,
            }],
        }
    }

    #[test]
    fn the_page_is_at_the_port_unless_that_could_not_be_opened() {
        let failed = || PartState::Failed {
            why: ApiError::new("node.port_in_use", "In use."),
        };
        let expected = "https://127.0.0.1:8443/";
        assert_eq!(
            address(&status("listener", PartState::Ok)).unwrap(),
            expected
        );
        // The page is there to say what is wrong with the others.
        assert_eq!(address(&status("database", failed())).unwrap(), expected);
        let refusal = address(&status("listener", failed())).unwrap_err();
        assert_eq!(refusal.error.code, "node.port_in_use");
    }
}
