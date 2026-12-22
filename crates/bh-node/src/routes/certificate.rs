//! The certificate of the service as the tray app shows it, and putting another one in its place.

use bh_http::{Access, Method, Request, Response, Router};
use bh_model::fingerprint::Fingerprint;
use bh_tls::CertInfo;
use serde::{Deserialize, Serialize};

use super::blocking;
use crate::certificate;
use crate::node::Node;

/// The answer of `GET /local/certificate` and of an exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertificateView {
    pub fingerprint: Fingerprint,
    pub subject: String,
    /// The DNS names and IP addresses it is made out for.
    pub names: Vec<String>,
    /// UTC, like `2026-12-22T14:03:07Z`.
    pub valid_from: String,
    pub valid_until: String,
    /// Issued by itself, as the one is that the service makes at its first start.
    pub self_signed: bool,
}

/// The body of `POST /local/certificate`. Without `Debug`, because it holds the password.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CertificateFile {
    /// The whole path of a PFX file, or of a PEM file with the certificate and its key, on the
    /// computer of the service.
    pub path: String,
    /// The password of a PFX file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

impl From<&CertInfo> for CertificateView {
    fn from(info: &CertInfo) -> Self {
        Self {
            fingerprint: info.fingerprint.clone(),
            subject: info.subject.clone(),
            names: info.names.clone(),
            valid_from: info.not_before.clone(),
            valid_until: info.not_after.clone(),
            self_signed: info.self_signed,
        }
    }
}

pub(super) fn add(node: &Node, router: &mut Router) {
    router
        .route(
            Method::Get,
            "/local/certificate",
            Access::Local,
            "Shows the certificate of the service.",
            node.handler(show),
        )
        .route(
            Method::Post,
            "/local/certificate",
            Access::LocalAdmin,
            "Takes another certificate from a file into use, without a restart.",
            node.handler(post),
        );
}

async fn show(node: Node, _: Request) -> Response {
    Response::json(&CertificateView::from(node.identity().info()))
}

async fn post(node: Node, request: Request) -> Result<Response, Response> {
    let file: CertificateFile = request.json()?;
    Ok(Response::json(&exchange(&node, file).await?))
}

async fn exchange(node: &Node, file: CertificateFile) -> Result<CertificateView, Response> {
    let node = node.clone();
    let exchanged =
        blocking(move || certificate::replace(&node, &file.path, file.password.as_deref())).await?;
    match exchanged {
        Ok(identity) => Ok(identity.info().into()),
        Err(refusal) => {
            let status = if refusal.is_internal { 500 } else { 400 };
            Err(Response::from_error(status, refusal.error))
        }
    }
}

#[cfg(test)]
mod tests {
    use bh_model::error::ApiError;
    use bh_model::service::ServiceInfo;
    use bh_tls::Trust;

    use super::*;
    use crate::Service;
    use crate::testing::{Folder, Running};

    #[tokio::test]
    async fn another_certificate_is_in_use_at_once() {
        let running = Running::start(|_| Service::new()).await;
        let node = &running.node;
        let before: CertificateView = running.client.get_json("/local/certificate").await.unwrap();
        assert_eq!(before.fingerprint, node.fingerprint());
        assert!(before.self_signed);

        let made = Folder::new();
        let new = bh_tls::load_or_create(&made.0, &["vms.example".to_owned()]).unwrap();
        let mut text = std::fs::read(made.0.join("cert.pem")).unwrap();
        text.extend(std::fs::read(made.0.join("key.pem")).unwrap());
        let path = made.0.join("both");
        std::fs::write(&path, text).unwrap();
        let file = CertificateFile {
            path: path.display().to_string(),
            password: None,
        };
        let after = exchange(node, file).await.unwrap();
        assert_eq!(&after.fingerprint, new.fingerprint());
        assert_eq!(after.names, ["vms.example"]);
        assert_eq!(&node.fingerprint(), new.fingerprint());

        // The new one at both ends of a new connection, and in the files.
        let pinned = Trust::Pinned(new.fingerprint().clone());
        node.client()
            .get_json::<ServiceInfo>(&running.address, "/api/info", &pinned)
            .await
            .unwrap();
        let folder = running.folder.places().certificate_folder;
        let stored = bh_tls::load_or_create(&folder, &[]).unwrap();
        assert_eq!(stored.fingerprint(), new.fingerprint());
    }

    #[tokio::test]
    async fn a_refusal_carries_code_and_values() {
        let running = Running::start(|_| Service::new()).await;
        let path = running.folder.0.join("gone.pfx").display().to_string();
        let file = CertificateFile {
            path: path.clone(),
            password: Some("secret".to_owned()),
        };
        let refused = exchange(&running.node, file).await.unwrap_err();
        assert_eq!(refused.status(), 400);
        let problem: ApiError = serde_json::from_slice(refused.body()).unwrap();
        assert_eq!(problem.code, "certificate.file_not_found");
        assert_eq!(problem.values["path"], path);
        assert!(!problem.error.contains("secret"));
    }
}
