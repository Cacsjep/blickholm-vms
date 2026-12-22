//! Entering the database, for the installer and the command line, and forgetting it.

use std::time::Duration;

use bh_config::ConfigError;
use bh_db::{ConnectOptions, Db, DbError};
use bh_http::{Access, Method, Request, Response, Router};
use bh_model::error::ApiError;
use bh_node::{SettingsView, settings_refused};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use super::{Database, options};
use crate::with;

/// Somebody waits in front of the window, so this is shorter than the limit of `bh-db`.
const TRY_LIMIT: Duration = Duration::from_secs(5);

/// The body of `PUT /local/settings/database`. It has no `Debug`, because of the password.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseChange {
    pub host: String,
    /// Wider than a port, so that 70000 gets an answer about ports and not about JSON.
    pub port: i64,
    pub name: String,
    pub user: String,
    pub password: String,
}

pub(super) fn add(database: &Database, router: &mut Router) {
    router
        .route(
            Method::Put,
            "/local/settings/database",
            Access::LocalAdmin,
            "Tries a database and uses it from now on, without a restart.",
            with(database, put),
        )
        .route(
            Method::Delete,
            "/local/settings/database",
            Access::LocalAdmin,
            "Forgets the database. What is stored in it stays there.",
            with(database, delete),
        );
}

async fn put(database: Database, request: Request) -> Result<Response, Response> {
    let wanted: DatabaseChange = request.json()?;
    Ok(Response::json(&set(&database, wanted).await?))
}

async fn delete(database: Database, _: Request) -> Result<Response, Response> {
    Ok(Response::json(&forget(&database).await?))
}

/// Saves a database that could be reached. Connecting for good and migrating follow in the
/// background, and the health part `database` shows them.
pub async fn set(database: &Database, wanted: DatabaseChange) -> Result<SettingsView, Response> {
    let wanted = checked(database, wanted)?;
    reach(options(&wanted))
        .await
        .map_err(|why| Response::from_error(409, why.api_error()))?;
    save(database, Some(wanted)).await
}

pub async fn forget(database: &Database) -> Result<SettingsView, Response> {
    save(database, None).await
}

fn checked(database: &Database, wanted: DatabaseChange) -> Result<bh_config::Database, Response> {
    let port = u16::try_from(wanted.port).map_err(|_| {
        let given = wanted.port;
        let sentence = format!("{given} is not a port: give a number from 1 to 65535.");
        let why = ApiError::new("settings.port_out_of_range", sentence);
        Response::from_error(400, why.with("given", given.to_string()))
    })?;
    let wanted = bh_config::Database {
        host: wanted.host,
        port,
        name: wanted.name,
        user: wanted.user,
        password: wanted.password,
    };
    let mut settings = database.node.settings();
    settings.database = Some(wanted.clone());
    settings
        .check(database.node.kind())
        .map_err(|problem| settings_refused(&problem))?;
    Ok(wanted)
}

async fn reach(options: ConnectOptions) -> Result<(), DbError> {
    let (host, port) = (options.host.clone(), options.port);
    match timeout(TRY_LIMIT, Db::connect(options)).await {
        Ok(connected) => connected.map(drop),
        Err(_) => Err(DbError::Unreachable {
            host,
            port,
            said: format!("no answer within {} seconds", TRY_LIMIT.as_secs()),
        }),
    }
}

async fn save(
    database: &Database,
    wanted: Option<bh_config::Database>,
) -> Result<SettingsView, Response> {
    let database = database.clone();
    let line = match &wanted {
        Some(new) => format!(
            "A local administrator set the database {:?} at {}:{}.",
            new.name, new.host, new.port
        ),
        None => "A local administrator removed the database from the settings.".to_owned(),
    };
    // A task of its own: when the caller goes away after the file was written, the service must
    // still change over to what the file says.
    let saving = tokio::spawn(async move {
        let changed = database
            .node
            .change_settings(move |settings| settings.database = wanted)
            .await?;
        bh_log::info!("{line}");
        database.renew();
        Ok::<_, ConfigError>(changed)
    });
    match saving.await {
        Ok(Ok(changed)) => Ok(SettingsView::new(&changed.settings, changed.restart_needed)),
        Ok(Err(problem)) => Err(settings_refused(&problem)),
        Err(ended) => {
            bh_log::error!("Saving the database settings failed: {ended}");
            Err(Response::error(
                500,
                "database.not_saved",
                "The service failed while it saved the database settings: see the log of the \
                 service, then try again.",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use bh_model::service::ServiceKind;

    use super::*;
    use crate::testing::{Folder, code_of, open, unreachable};

    fn change(settings: bh_config::Database) -> DatabaseChange {
        DatabaseChange {
            host: settings.host,
            port: i64::from(settings.port),
            name: settings.name,
            user: settings.user,
            password: settings.password,
        }
    }

    #[tokio::test]
    async fn a_wrong_value_is_refused_before_anything_is_tried() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let database = Database::new(&node);
        let mut large_port = change(unreachable());
        large_port.port = 70_000;
        let mut no_port = change(unreachable());
        no_port.port = 0;
        let mut no_host = change(unreachable());
        no_host.host = String::new();
        for (wanted, code) in [
            (large_port, "settings.port_out_of_range"),
            (no_port, "settings.port_zero"),
            (no_host, "settings.empty_value"),
        ] {
            let refusal = set(&database, wanted).await.unwrap_err();
            assert_eq!(refusal.status(), 400);
            assert_eq!(code_of(&refusal), code);
        }
        assert_eq!(node.settings().database, None);
    }

    #[tokio::test]
    async fn a_database_that_cannot_be_reached_is_not_saved() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let database = Database::new(&node);
        let refusal = set(&database, change(unreachable())).await.unwrap_err();
        assert_eq!(refusal.status(), 409);
        assert_eq!(code_of(&refusal), "database.unreachable");
        assert_eq!(node.settings().database, None);
        assert!(!folder.places().settings_file.exists());
    }

    #[tokio::test]
    async fn forgetting_takes_it_out_of_the_settings_and_of_use() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        node.change_settings(|settings| settings.database = Some(unreachable()))
            .await
            .unwrap();
        let database = Database::new(&node);
        let before = database.get().err().unwrap();
        assert_eq!(code_of(&before), "database.connecting");
        let view = forget(&database).await.unwrap();
        assert_eq!(view.database, None);
        assert_eq!(node.settings().database, None);
        let after = database.get().err().unwrap();
        assert_eq!(code_of(&after), "database.not_set");
    }
}
