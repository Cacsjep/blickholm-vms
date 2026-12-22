//! The database of the management server: reaching it, keeping it reached, and exchanging it
//! while the service runs. How it is stands in the health part `database`.

mod keeper;
mod routes;

use std::sync::Arc;

use bh_db::{ConnectOptions, Db, DbError};
use bh_http::Response;
use bh_model::error::ApiError;
use bh_node::{Activity, Health, Node, Service};
use tokio::sync::watch;

pub(crate) use bh_devices::query_error;
pub use routes::{DatabaseChange, forget, set};

/// The name of the health part and of the work.
const PART: &str = "database";

pub fn add(node: &Node, service: &mut Service) -> Database {
    let database = Database::new(node);
    routes::add(&database, service.routes());
    service.work(PART, keeper::keep(database.clone()));
    database
}

/// What the features hold to reach the database. Clones are the same one.
#[derive(Clone)]
pub struct Database {
    node: Node,
    state: Arc<watch::Sender<State>>,
}

struct State {
    /// Counts the changes of the settings, so that what was found out about the old database is
    /// never told about the new one.
    generation: u64,
    db: Result<Db, ApiError>,
}

/// What the keeper found out. The health part and the answer of the routes both come from it.
enum News {
    Ready(Db),
    Working(Activity),
    Failed(ApiError),
}

impl Database {
    fn new(node: &Node) -> Self {
        let database = Self {
            node: node.clone(),
            state: Arc::new(watch::Sender::new(State {
                generation: 0,
                db: Err(not_set()),
            })),
        };
        database.renew();
        database
    }

    /// The database, or why there is none right now.
    pub fn state(&self) -> Result<Db, ApiError> {
        self.state.borrow().db.clone()
    }

    /// The database, or the finished 503 that says why there is none right now.
    pub fn get(&self) -> Result<Db, Response> {
        self.state().map_err(|why| Response::from_error(503, why))
    }

    /// Lets go of the database in use and begins with the one the settings name now.
    fn renew(&self) {
        self.state.send_modify(|state| {
            state.generation = state.generation.wrapping_add(1);
            let news = match self.node.settings().database {
                Some(settings) => News::Working(connecting(&options(&settings))),
                None => News::Failed(not_set()),
            };
            state.db = news.tell(self.node.health());
        });
    }

    /// The database with its generation, as the features know it.
    pub(crate) fn current(&self) -> Result<(u64, Db), ApiError> {
        let state = self.state.borrow();
        let db = state.db.clone()?;
        Ok((state.generation, db))
    }

    fn generation(&self) -> u64 {
        self.state.borrow().generation
    }

    /// Completes when `generation` is over.
    async fn renewed(&self, generation: u64) {
        let mut seen = self.state.subscribe();
        // The only error is a sender that is gone, and `self` holds it.
        let _ = seen.wait_for(|state| state.generation != generation).await;
    }

    /// The health part is set under the same lock, so that both always say the same.
    fn report(&self, generation: u64, news: News) {
        self.state.send_if_modified(|state| {
            let is_current = state.generation == generation;
            if is_current {
                state.db = news.tell(self.node.health());
            }
            is_current
        });
    }
}

impl News {
    fn tell(self, health: &Health) -> Result<Db, ApiError> {
        match self {
            Self::Ready(db) => {
                health.ok(PART);
                Ok(db)
            }
            Self::Working(what) => {
                let sentence = format!(
                    "The database is not ready yet: {} Try again in a moment.",
                    what.sentence
                );
                let mut why = ApiError::new(&what.code, sentence);
                why.values = what.values.clone();
                health.working(PART, what);
                Err(why)
            }
            Self::Failed(why) => {
                health.failed(PART, why.clone());
                Err(why)
            }
        }
    }
}

/// The answer to a request whose query failed.
pub(crate) fn query_failed(problem: &DbError) -> Response {
    let status = match problem {
        DbError::Duplicate { .. } => 409,
        DbError::BadValue { .. } | DbError::Other { .. } => 500,
        _ => 503,
    };
    Response::from_error(status, query_error(problem))
}

fn not_set() -> ApiError {
    ApiError::new(
        "database.not_set",
        "The database was not set up, which the installer does: run the repair of the installer, \
         or as an expert enter it on the command line with “bh-ctl management database”.",
    )
}

fn connecting(options: &ConnectOptions) -> Activity {
    let sentence = format!(
        "Connecting to the database {:?} at {}:{}.",
        options.name, options.host, options.port
    );
    about("database.connecting", sentence, options)
}

fn migrating(options: &ConnectOptions) -> Activity {
    let sentence = format!(
        "Bringing the tables of the database {:?} to the version of this program.",
        options.name
    );
    about("database.migrating", sentence, options)
}

fn about(code: &str, sentence: String, options: &ConnectOptions) -> Activity {
    Activity::new(code, sentence)
        .with("host", &options.host)
        .with("port", options.port.to_string())
        .with("name", &options.name)
}

fn options(settings: &bh_config::Database) -> ConnectOptions {
    ConnectOptions {
        host: settings.host.clone(),
        port: settings.port,
        name: settings.name.clone(),
        user: settings.user.clone(),
        password: settings.password.clone(),
    }
}

#[cfg(test)]
mod tests {
    use bh_model::service::ServiceKind;
    use bh_node::PartState;

    use super::*;
    use crate::testing::{Folder, code_of, open, part};

    #[test]
    fn without_a_database_routes_and_health_say_what_to_do() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let refusal = Database::new(&node).get().err().unwrap();
        assert_eq!(refusal.status(), 503);
        assert_eq!(code_of(&refusal), "database.not_set");
        let why = not_set();
        assert_eq!(part(&node, PART), Some(PartState::Failed { why }));
    }

    #[test]
    fn work_that_goes_on_is_a_503_with_its_code() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let database = Database::new(&node);
        let what = Activity::new("database.migrating", "Busy.").with("name", "vms");
        database.report(database.generation(), News::Working(what.clone()));
        let refusal = database.get().err().unwrap();
        assert_eq!(refusal.status(), 503);
        let error: ApiError = serde_json::from_slice(refusal.body()).unwrap();
        assert_eq!(error.code, "database.migrating");
        assert_eq!(error.values["name"], "vms");
        assert_eq!(part(&node, PART), Some(PartState::Working { what }));
    }

    #[test]
    fn news_about_an_old_database_is_dropped() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let database = Database::new(&node);
        let old = database.generation();
        database.renew();
        database.report(old, News::Failed(ApiError::new("database.failed", "Old.")));
        let refusal = database.get().err().unwrap();
        assert_eq!(code_of(&refusal), "database.not_set");
        let why = not_set();
        assert_eq!(part(&node, PART), Some(PartState::Failed { why }));
    }

    #[test]
    fn a_failed_query_has_the_status_of_its_cause() {
        let said = || "x".to_owned();
        let cases = [
            (DbError::TimedOut, 503),
            (DbError::ConnectionLost { said: said() }, 503),
            (DbError::Other { said: said() }, 500),
            (DbError::Duplicate { rule: said() }, 409),
        ];
        for (problem, status) in cases {
            let answer = query_failed(&problem);
            assert_eq!(answer.status(), status, "{problem}");
            assert_eq!(code_of(&answer), problem.code());
        }
    }
}
