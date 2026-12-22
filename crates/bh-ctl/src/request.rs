//! Which route a command asks, and with what.

use bh_http::Method;
use bh_node::{CertificateFile, PortChange};
use serde::Serialize;

use crate::arguments::Command;

pub(crate) const STATUS: &str = "/local/status";
const SETTINGS: &str = "/local/settings";
const DATABASE: &str = "/local/settings/database";
const CERTIFICATE: &str = "/local/certificate";
const MANAGEMENT: &str = "/local/management";

/// The body of `PUT /local/settings/database`, as the management server reads it.
#[derive(Serialize)]
struct DatabaseChange<'a> {
    host: &'a str,
    port: i64,
    name: &'a str,
    user: &'a str,
    password: String,
}

/// The body of `PUT /local/management`, as the recording server reads it.
#[derive(Serialize)]
struct ManagementChange<'a> {
    address: &'a str,
    replace: bool,
}

/// It has no `Debug`, because the body can hold a password.
pub(crate) struct Request {
    pub(crate) method: Method,
    pub(crate) path: String,
    pub(crate) body: Option<Vec<u8>>,
}

fn ask(method: Method, path: &str) -> Request {
    Request {
        method,
        path: path.to_owned(),
        body: None,
    }
}

fn send<T: Serialize>(method: Method, path: &str, body: &T) -> Result<Request, serde_json::Error> {
    Ok(Request {
        body: Some(serde_json::to_vec(body)?),
        ..ask(method, path)
    })
}

/// The request of a command. `password` is the one the command names, read by now.
pub(crate) fn of(
    command: &Command,
    password: Option<String>,
) -> Result<Request, serde_json::Error> {
    use Method::{Delete, Get, Post, Put};

    Ok(match command {
        Command::Status => ask(Get, STATUS),
        Command::Restart { .. } => ask(Post, "/local/restart"),
        Command::PortShow | Command::DatabaseShow => ask(Get, SETTINGS),
        Command::PortSet(port) => send(Put, "/local/settings/port", &PortChange { port: *port })?,
        Command::CertificateShow => ask(Get, CERTIFICATE),
        Command::CertificateExchange { path, .. } => {
            let file = CertificateFile {
                path: path.clone(),
                password,
            };
            send(Post, CERTIFICATE, &file)?
        }
        Command::LogTail { lines: None } => ask(Get, "/local/log/tail"),
        Command::LogTail { lines: Some(lines) } => {
            ask(Get, &format!("/local/log/tail?lines={lines}"))
        }
        Command::LogFolder => ask(Get, "/local/log"),
        Command::DatabaseSet {
            host,
            port,
            name,
            user,
            ..
        } => {
            let database = DatabaseChange {
                host,
                port: *port,
                name,
                user,
                password: password.unwrap_or_default(),
            };
            send(Put, DATABASE, &database)?
        }
        Command::DatabaseForget => ask(Delete, DATABASE),
        Command::Setup => ask(Get, "/local/setup"),
        Command::ManagementShow => ask(Get, MANAGEMENT),
        Command::ManagementSet { address, replace } => {
            let wanted = ManagementChange {
                address,
                replace: *replace,
            };
            send(Put, MANAGEMENT, &wanted)?
        }
        Command::ManagementForget => ask(Delete, MANAGEMENT),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::arguments::{Password, Secret};

    fn made(command: &Command, password: Option<&str>) -> (Method, String, Value) {
        let request = of(command, password.map(str::to_owned)).unwrap();
        let body = request
            .body
            .map_or(Value::Null, |body| serde_json::from_slice(&body).unwrap());
        (request.method, request.path, body)
    }

    #[test]
    fn a_command_asks_its_route() {
        assert_eq!(
            made(&Command::LogTail { lines: Some(7) }, None),
            (
                Method::Get,
                "/local/log/tail?lines=7".to_owned(),
                Value::Null
            )
        );
        assert_eq!(
            made(&Command::PortSet(70_000), None),
            (
                Method::Put,
                "/local/settings/port".to_owned(),
                json!({ "port": 70_000 })
            )
        );
        let exchange = Command::CertificateExchange {
            path: "/a.pfx".to_owned(),
            password: None,
        };
        assert_eq!(made(&exchange, None).2, json!({ "path": "/a.pfx" }));
    }

    #[test]
    fn the_password_goes_into_the_body() {
        let command = Command::DatabaseSet {
            host: "db.example".to_owned(),
            port: 5432,
            name: "vms".to_owned(),
            user: "u".to_owned(),
            password: Password::Given(Secret("pw".to_owned())),
        };
        let (method, path, body) = made(&command, Some("pw"));
        assert_eq!((method, path.as_str()), (Method::Put, DATABASE));
        assert_eq!(
            body,
            json!({"host":"db.example","port":5432,"name":"vms","user":"u","password":"pw"})
        );
    }
}
