//! What `bh-action` asks of this service, answered from the database.

use std::collections::BTreeMap;

use bh_action::{Caller, Ended, Entry, Host, Later, Way};
use bh_model::access::Held;
use bh_model::action::{Effect, MAX_TARGETS, Selection};
use bh_model::audit::{AuditEntry, AuditTarget};
use bh_model::error::ApiError;
use bh_model::id::{Kind, SiteId};
use bh_model::site::line;

use crate::database::{Database, query_error};

/// The installation as one request sees it.
pub(super) struct Installation {
    database: Database,
    /// Where the request came from, for the audit log.
    from: String,
}

impl Installation {
    pub(super) fn new(database: &Database, from: String) -> Self {
        Self {
            database: database.clone(),
            from,
        }
    }

    /// The line of every server there is.
    async fn servers(&self) -> Result<BTreeMap<String, Vec<SiteId>>, ApiError> {
        let db = self.database.state()?;
        let sites = db.sites().await.map_err(|why| query_error(&why))?;
        let servers = db.servers().await.map_err(|why| query_error(&why))?;
        let lines = servers.iter().map(|server| {
            let site = server.site.as_ref();
            let line = site.map(|site| line(&sites, site)).unwrap_or_default();
            (server.id.as_str().to_owned(), line)
        });
        Ok(lines.collect())
    }
}

impl Host for Installation {
    fn held<'a>(&'a self, caller: &'a Caller) -> Later<'a, Result<Vec<Held>, ApiError>> {
        Box::pin(async move {
            let db = self.database.state()?;
            let held = db.held_by(&caller.user.id).await;
            held.map_err(|why| query_error(&why))
        })
    }

    fn lines<'a>(
        &'a self,
        kind: Kind,
        ids: &'a [String],
    ) -> Later<'a, Result<BTreeMap<String, Vec<SiteId>>, ApiError>> {
        Box::pin(async move {
            if kind != Kind::Server {
                return Err(no_place(kind));
            }
            let mut all = self.servers().await?;
            let wanted = ids.iter().filter_map(|id| all.remove_entry(id));
            Ok(wanted.collect())
        })
    }

    fn select<'a>(
        &'a self,
        kind: Kind,
        selection: &'a Selection,
    ) -> Later<'a, Result<Option<Vec<String>>, ApiError>> {
        Box::pin(async move {
            let Selection { site: Some(site) } = selection else {
                return Ok(None);
            };
            if kind != Kind::Server {
                return Ok(None);
            }
            // What lies in a site below lies in this one too.
            let found = self.servers().await?.into_iter();
            let found = found.filter(|(_, line)| line.contains(site));
            Ok(Some(
                found.map(|(id, _)| id).take(MAX_TARGETS + 1).collect(),
            ))
        })
    }

    fn record<'a>(&'a self, entry: Entry<'a>) -> Later<'a, ()> {
        Box::pin(async move { self.audit(&entry).await })
    }
}

impl Installation {
    /// The one place where audit entries are written.
    async fn audit(&self, entry: &Entry<'_>) {
        // An open page reads every few seconds, and that is nothing anybody has to answer for.
        if entry.effect == Effect::Reads && entry.ended == Ended::Done {
            return;
        }
        if let Err(why) = self.store(entry).await {
            // The action has ended, so the log is the last place that can keep the entry.
            bh_log::error!(
                "An entry of the audit log could not be stored: {} {}",
                why.error,
                self.sentence(entry)
            );
        }
    }

    async fn store(&self, entry: &Entry<'_>) -> Result<(), ApiError> {
        let written = self.written(entry).map_err(|why| {
            let sentence = format!("Its values cannot be written: {why}.");
            ApiError::new("audit.bad_value", sentence)
        })?;
        let db = self.database.state()?;
        let added = db.add_audit(&written).await;
        added.map_err(|why| query_error(&why))
    }

    fn written(&self, entry: &Entry<'_>) -> Result<AuditEntry, serde_json::Error> {
        let (way, key) = match &entry.caller.way {
            Way::Page => ("page", None),
            Way::SmartBar => ("smart_bar", None),
            Way::Mcp { key } => ("mcp", Some(key.clone())),
            Way::Agent => ("agent", None),
        };
        Ok(AuditEntry {
            user: Some(entry.caller.user.id.clone()),
            who: entry.caller.user.name.clone(),
            way: way.to_owned(),
            key,
            from: Some(self.from.clone()),
            action: entry.action.to_owned(),
            target: entry.target.map(|(kind, id)| AuditTarget {
                kind,
                id: id.to_owned(),
            }),
            trial: entry.trial,
            failed: match &entry.ended {
                Ended::Done => None,
                Ended::Failed { code } => Some(code.clone()),
            },
            before: serde_json::from_value(entry.before.clone())?,
            after: serde_json::from_value(entry.after.clone())?,
        })
    }

    fn sentence(&self, entry: &Entry<'_>) -> String {
        let tried = if entry.trial { "tried" } else { "ran" };
        let target = match entry.target {
            Some((kind, id)) => format!(" on the {} {id}", kind.as_str()),
            None => String::new(),
        };
        let ended = match &entry.ended {
            Ended::Done => format!("done, before {}, after {}", entry.before, entry.after),
            Ended::Failed { code } => format!("failed with {code}"),
        };
        format!(
            "Audit: the user {:?} at {} ({:?}) {tried} {}{target}: {ended}.",
            entry.caller.user.name, self.from, entry.caller.way, entry.action
        )
    }
}

/// An action was added for a kind that this file does not know yet.
fn no_place(kind: Kind) -> ApiError {
    let kind = kind.as_str();
    let sentence = format!(
        "Nothing was done, because the service cannot tell where a {kind} lies. This is a \
         mistake in the program: report it to Blickholm."
    );
    ApiError::new("action.no_place", sentence).with("kind", kind)
}

#[cfg(test)]
mod tests {
    use bh_action::Way;
    use bh_model::id::UserId;
    use bh_model::service::ServiceKind;
    use bh_model::user::User;
    use bh_node::Service;
    use serde_json::json;

    use super::*;
    use crate::testing::{Folder, open};

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    fn caller() -> Caller {
        Caller {
            user: User {
                id: UserId::parse(ID).unwrap(),
                name: "admin".to_owned(),
            },
            way: Way::Page,
        }
    }

    fn without_a_database(folder: &Folder) -> Installation {
        let node = open(ServiceKind::Management, folder);
        let database = crate::database::add(&node, &mut Service::new());
        Installation::new(&database, "192.0.2.7".to_owned())
    }

    #[tokio::test]
    async fn without_a_database_nobody_holds_anything() {
        let folder = Folder::new();
        let host = without_a_database(&folder);
        let why = host.held(&caller()).await.unwrap_err();
        assert_eq!(why.code, "database.not_set");
        let ids = [ID.to_owned()];
        let why = host.lines(Kind::Server, &ids).await.unwrap_err();
        assert_eq!(why.code, "database.not_set");
        let why = host.lines(Kind::Role, &ids).await.unwrap_err();
        assert_eq!(why.code, "action.no_place");
    }

    #[test]
    fn an_audit_entry_says_who_did_what_from_where_and_how_it_ended() {
        let folder = Folder::new();
        let host = without_a_database(&folder);
        let caller = caller();
        let done = Entry {
            caller: &caller,
            action: "server.accept",
            effect: Effect::Changes,
            target: Some((Kind::Server, ID)),
            trial: false,
            ended: Ended::Done,
            before: json!({ "state": "pending" }),
            after: json!({ "state": "accepted" }),
        };
        assert_eq!(
            host.sentence(&done),
            format!(
                "Audit: the user \"admin\" at 192.0.2.7 (Page) ran server.accept on the server \
                 {ID}: done, before {{\"state\":\"pending\"}}, after {{\"state\":\"accepted\"}}."
            )
        );
        let written = host.written(&done).unwrap();
        let expected = json!({
            "user": ID, "who": "admin", "way": "page", "key": null, "from": "192.0.2.7",
            "action": "server.accept", "target": { "kind": "server", "id": ID },
            "trial": false, "failed": null,
            "before": { "state": "pending" }, "after": { "state": "accepted" }
        });
        assert_eq!(serde_json::to_value(written).unwrap(), expected);

        let failed = Entry {
            target: None,
            trial: true,
            ended: Ended::Failed {
                code: "action.not_allowed".to_owned(),
            },
            ..done
        };
        let written = host.written(&failed).unwrap();
        assert_eq!(written.failed.as_deref(), Some("action.not_allowed"));
        assert!(written.trial && written.target.is_none());
        assert_eq!(
            host.sentence(&failed),
            "Audit: the user \"admin\" at 192.0.2.7 (Page) tried server.accept: failed with \
             action.not_allowed."
        );
    }
}
