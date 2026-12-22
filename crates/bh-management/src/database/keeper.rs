//! The work that connects to the database, migrates it, and watches that it stays reachable.

use std::time::Duration;

use bh_db::{ConnectOptions, Db, DbError};
use bh_node::Activity;
use tokio::time::sleep;

use super::{Database, News, connecting, migrating, options};

const FIRST_PAUSE: Duration = Duration::from_secs(2);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// How often a database in use is asked whether it is still there. Without it the health part
/// would stay "ok" while the database is gone.
const WATCH_PAUSE: Duration = Duration::from_secs(30);

/// In the order in which they are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Connecting,
    Migrating,
}

impl Step {
    fn activity(self, options: &ConnectOptions) -> Activity {
        match self {
            Self::Connecting => connecting(options),
            Self::Migrating => migrating(options),
        }
    }
}

/// Runs until the stop. A migration that is cut off is rolled back by Postgres.
pub(super) async fn keep(database: Database) {
    tokio::select! {
        biased;
        () = database.node.stop().wait() => {}
        () = follow(&database) => {}
    }
}

/// Holds the database of the settings and begins anew whenever they change.
async fn follow(database: &Database) {
    loop {
        // Read before the settings: a change in between ends this round at once.
        let generation = database.generation();
        tokio::select! {
            biased;
            () = database.renewed(generation) => {}
            () = hold(database, generation) => {}
        }
    }
}

/// Never returns: the caller drops it when the settings change.
async fn hold(database: &Database, generation: u64) {
    let Some(settings) = database.node.settings().database else {
        return std::future::pending().await;
    };
    let options = options(&settings);
    let mut failed = None;
    let mut attempt: u32 = 0;
    loop {
        let (step, why) = match open(database, generation, &options, failed).await {
            Ok(db) => {
                attempt = 0;
                database.report(generation, News::Ready(db.clone()));
                (Step::Connecting, lost(&db).await)
            }
            Err(failure) => failure,
        };
        database.report(generation, News::Failed(why.api_error()));
        failed = Some(step);
        sleep(pause(attempt)).await;
        attempt = attempt.saturating_add(1);
    }
}

/// `failed` is the step at which the last attempt ended.
async fn open(
    database: &Database,
    generation: u64,
    options: &ConnectOptions,
    failed: Option<Step>,
) -> Result<Db, (Step, DbError)> {
    let show = |step: Step| {
        if is_shown(step, failed) {
            database.report(generation, News::Working(step.activity(options)));
        }
    };
    show(Step::Connecting);
    let db = Db::connect(options.clone())
        .await
        .map_err(|why| (Step::Connecting, why))?;
    show(Step::Migrating);
    db.migrate().await.map_err(|why| (Step::Migrating, why))?;
    Ok(db)
}

/// While it tries again, the reason of the failure stays to be read until it got further than the
/// last time. Otherwise the reason would flicker, and every attempt would be two log lines.
fn is_shown(step: Step, failed: Option<Step>) -> bool {
    failed.is_none_or(|before| step > before)
}

/// Completes when the database no longer answers. `bh-db` has then already tried a new connection.
async fn lost(db: &Db) -> DbError {
    loop {
        sleep(WATCH_PAUSE).await;
        // Any query does; there is no such setting.
        if let Err(why) = db.setting("database.watch").await {
            return why;
        }
    }
}

fn pause(attempt: u32) -> Duration {
    FIRST_PAUSE
        .saturating_mul(2_u32.saturating_pow(attempt))
        .min(LONGEST_PAUSE)
}

#[cfg(test)]
mod tests {
    use bh_node::PartState;
    use serde_json::Value;

    use super::*;
    use crate::testing::{Running, part, refused, unreachable, until};

    #[test]
    fn the_pause_grows_to_a_minute() {
        let seconds: Vec<u64> = (0..7).map(|attempt| pause(attempt).as_secs()).collect();
        assert_eq!(seconds, [2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(pause(u32::MAX), LONGEST_PAUSE);
    }

    #[test]
    fn a_retry_shows_only_steps_beyond_the_failed_one() {
        use Step::{Connecting, Migrating};
        assert!(is_shown(Connecting, None) && is_shown(Migrating, None));
        assert!(!is_shown(Connecting, Some(Connecting)));
        assert!(is_shown(Migrating, Some(Connecting)));
        assert!(!is_shown(Migrating, Some(Migrating)));
    }

    #[tokio::test]
    async fn an_unreachable_database_is_named_and_the_stop_does_not_wait_for_it() {
        let settings = unreachable();
        let port = settings.port.to_string();
        let running = Running::start(Some(settings), crate::features).await;
        let node = running.node.clone();
        until(|| matches!(part(&node, "database"), Some(PartState::Failed { .. }))).await;
        let listed = running.client.get_json::<Value>("/local/registrations");
        let (status, error) = refused(listed.await);
        assert_eq!((status, error.code.as_str()), (503, "database.unreachable"));
        assert_eq!(error.values["port"], port);
        running.end().await;
    }
}
