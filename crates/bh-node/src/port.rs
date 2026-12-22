//! The network port of the service: taking it, and why it cannot be taken.

use std::io;
use std::net::Ipv4Addr;

use bh_model::error::ApiError;
use tokio::net::TcpListener;

/// Listens on every IPv4 address of this computer.
pub(crate) async fn bind(port: u16) -> Result<TcpListener, ApiError> {
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
        .await
        .map_err(|problem| refused(port, &problem))
}

fn refused(port: u16, problem: &io::Error) -> ApiError {
    let answer = match problem.kind() {
        io::ErrorKind::AddrInUse => ApiError::new(
            "node.port_in_use",
            format!(
                "The port {port} is used by another program: stop that program, or choose \
                 another port in the settings."
            ),
        ),
        io::ErrorKind::PermissionDenied => ApiError::new(
            "node.port_not_allowed",
            format!(
                "The system does not let this service use the port {port} ({problem}): choose \
                 another port in the settings, above 1023 on Linux and outside the reserved \
                 ranges on Windows."
            ),
        )
        .with("reason", problem.to_string()),
        _ => ApiError::new(
            "node.port_unusable",
            format!(
                "The port {port} could not be opened ({problem}): choose another port in the \
                 settings."
            ),
        )
        .with("reason", problem.to_string()),
    };
    answer.with("port", port.to_string())
}

/// A port as it was asked for, which can be any number.
pub(crate) fn valid(given: i64) -> Result<u16, ApiError> {
    u16::try_from(given)
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| {
            ApiError::new(
                "settings.port_out_of_range",
                format!("{given} is not a port: give a number from 1 to 65535."),
            )
            .with("given", given.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_from_1_to_65535() {
        assert_eq!(valid(1).unwrap(), 1);
        assert_eq!(valid(65535).unwrap(), 65535);
        for given in [i64::MIN, -1, 0, 65536, i64::MAX] {
            let refusal = valid(given).unwrap_err();
            assert_eq!(refusal.code, "settings.port_out_of_range");
            assert_eq!(refusal.values["given"], given.to_string());
        }
    }

    #[tokio::test]
    async fn a_port_in_use_is_named() {
        let holder = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.unwrap();
        let port = holder.local_addr().unwrap().port();
        let refusal = bind(port).await.unwrap_err();
        assert_eq!(refusal.code, "node.port_in_use");
        assert_eq!(refusal.values["port"], port.to_string());
        assert!(refusal.error.contains(&port.to_string()));
        drop(holder);
        assert!(bind(port).await.is_ok());
    }

    #[test]
    fn other_reasons_have_codes_of_their_own() {
        let code = |kind: io::ErrorKind| refused(80, &io::Error::from(kind)).code;
        assert_eq!(
            code(io::ErrorKind::PermissionDenied),
            "node.port_not_allowed"
        );
        assert_eq!(code(io::ErrorKind::Other), "node.port_unusable");
    }
}
