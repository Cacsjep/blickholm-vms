//! Asks the service again and again how it is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bh_http::{ClientError, LocalClient, LocalName};
use bh_model::service::ServiceKind;
use bh_node::{Status, service_name, spec};
use tokio::sync::Notify;
use tokio::time::timeout;

use crate::state::{Look, State};
use crate::system;

const EVERY: Duration = Duration::from_secs(5);
/// While the window is open.
const EVERY_WHILE_SHOWN: Duration = Duration::from_secs(2);
const ANSWER_LIMIT: Duration = Duration::from_secs(5);

/// Whether the window is open, which makes the watch look more often.
#[derive(Default)]
pub(crate) struct Attention {
    is_shown: AtomicBool,
    changed: Notify,
}

impl Attention {
    pub(crate) fn set(&self, is_shown: bool) {
        self.is_shown.store(is_shown, Ordering::Release);
        self.changed.notify_one();
    }

    /// Waits until it is time to look again.
    async fn pause(&self) {
        let every = if self.is_shown.load(Ordering::Acquire) {
            EVERY_WHILE_SHOWN
        } else {
            EVERY
        };
        // The limit passing is the usual case.
        let _ = timeout(every, self.changed.notified()).await;
    }
}

/// Tells every change of how the service looks and of whether the taskbar is light. It ends with
/// the runtime it runs on.
pub(crate) async fn watch(
    service: ServiceKind,
    client: LocalClient,
    attention: &Attention,
    tell: impl Fn(Look, bool),
) {
    let mut before: Option<(Look, bool)> = None;
    loop {
        let mut look = look(service, &client).await;
        if let Some((last, _)) = &before {
            // A service that does not answer has the role it had.
            look.role = look.role.or(last.role);
        }
        let now = Some((look, system::is_taskbar_light()));
        if before != now {
            if let Some((look, is_light)) = &now {
                tell(look.clone(), *is_light);
            }
            before = now;
        }
        attention.pause().await;
    }
}

async fn look(service: ServiceKind, client: &LocalClient) -> Look {
    let answer = timeout(ANSWER_LIMIT, client.get_json::<Status>("/local/status"))
        .await
        .unwrap_or_else(|_| {
            Err(ClientError::TimedOut {
                to: LocalName::for_service(service_name(service)).to_string(),
                connected: true,
            })
        });
    let look = Look::from_answer(&answer);
    if look.state != State::Unreachable {
        return look;
    }
    let installed = tokio::task::spawn_blocking(move || bh_service::query(&spec(service)));
    match timeout(ANSWER_LIMIT, installed).await {
        Ok(Ok(installed)) => look.explained(installed),
        _ => look,
    }
}
