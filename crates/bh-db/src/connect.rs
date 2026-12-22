//! The one connection of a service to its database, opened again when it was lost.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_postgres::config::SslMode;
use tokio_postgres::types::{ToSql, Type};
use tokio_postgres::{Client, Config, NoTls, Row};

use crate::error::{DbError, said};

const CONNECT_LIMIT: Duration = Duration::from_secs(10);
const QUERY_LIMIT: Duration = Duration::from_secs(10);

/// Where the database is and who asks. On Unix a `host` that starts with `/` is the folder of
/// Postgres' socket.
#[derive(Clone)]
pub struct ConnectOptions {
    pub host: String,
    pub port: u16,
    pub name: String,
    pub user: String,
    pub password: String,
}

/// Written by hand so that the password never reaches a log line.
impl fmt::Debug for ConnectOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectOptions")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("name", &self.name)
            .field("user", &self.user)
            .field("password", &"***")
            .finish()
    }
}

impl ConnectOptions {
    fn unanswered(&self) -> DbError {
        DbError::Unreachable {
            host: self.host.clone(),
            port: self.port,
            said: format!("no answer within {} seconds", CONNECT_LIMIT.as_secs()),
        }
    }
}

/// The database. A clone uses the same connection.
#[derive(Clone)]
pub struct Db {
    shared: Arc<Shared>,
}

struct Shared {
    options: ConnectOptions,
    /// Held while a new connection is opened, never while a query runs.
    live: Mutex<Arc<Live>>,
}

impl Db {
    pub async fn connect(options: ConnectOptions) -> Result<Self, DbError> {
        let live = Live::open(&options, QUERY_LIMIT).await?;
        Ok(Self {
            shared: Arc::new(Shared {
                options,
                live: Mutex::new(Arc::new(live)),
            }),
        })
    }

    pub(crate) fn options(&self) -> &ConnectOptions {
        &self.shared.options
    }

    /// Runs one statement whose parameters are all text. When the connection turns out to be
    /// gone it runs once more on a new one, and nobody knows whether the first run still
    /// counted: a statement given to this function must do no harm when it runs twice.
    pub(crate) async fn rows(&self, sql: &str, values: &[&str]) -> Result<Vec<Row>, DbError> {
        match self.live().await?.rows(sql, values).await {
            Err(DbError::ConnectionLost { said }) => {
                bh_log::warn!("The connection to the database was lost ({said}), trying again.");
                self.live().await?.rows(sql, values).await
            }
            answer => answer,
        }
    }

    /// The limit covers the wait for the lock too, or a row of callers would each wait for the
    /// failed attempts of all before them.
    async fn live(&self) -> Result<Arc<Live>, DbError> {
        timeout(CONNECT_LIMIT, self.current_or_new())
            .await
            .unwrap_or_else(|_| Err(self.shared.options.unanswered()))
    }

    async fn current_or_new(&self) -> Result<Arc<Live>, DbError> {
        let mut live = self.shared.live.lock().await;
        if !live.is_usable() {
            *live = Arc::new(Live::open(&self.shared.options, QUERY_LIMIT).await?);
        }
        Ok(Arc::clone(&live))
    }
}

/// One open connection together with the task that moves its bytes.
pub(crate) struct Live {
    pub(crate) client: Client,
    task: JoinHandle<()>,
    /// Set when a query ran out of time: later ones would wait behind it.
    spent: AtomicBool,
}

impl Live {
    /// `limit` is how long the server itself lets a statement run, so that one we stopped
    /// waiting for does not go on for ever.
    pub(crate) async fn open(options: &ConnectOptions, limit: Duration) -> Result<Self, DbError> {
        let mut config = Config::new();
        config
            .host(options.host.as_str())
            .port(options.port)
            .dbname(options.name.as_str())
            .user(options.user.as_str())
            .password(&options.password)
            .application_name("blickholm-vms")
            .options(format!("-c statement_timeout={}", limit.as_millis()))
            .ssl_mode(SslMode::Disable);
        let (client, connection) = timeout(CONNECT_LIMIT, config.connect(NoTls))
            .await
            .map_err(|_| options.unanswered())?
            .map_err(|error| {
                let address = (options.host.as_str(), options.port);
                DbError::from_connect(&error, address, &options.user, &options.name)
            })?;
        let task = tokio::spawn(async move {
            if let Err(error) = connection.await {
                bh_log::warn!("The connection to the database ended ({}).", said(&error));
            }
        });
        Ok(Self {
            client,
            task,
            spent: AtomicBool::new(false),
        })
    }

    fn is_usable(&self) -> bool {
        !self.spent.load(Ordering::Relaxed) && !self.client.is_closed()
    }

    async fn rows(&self, sql: &str, values: &[&str]) -> Result<Vec<Row>, DbError> {
        let typed: Vec<(&(dyn ToSql + Sync), Type)> = values
            .iter()
            .map(|value| (value as &(dyn ToSql + Sync), Type::TEXT))
            .collect();
        let answer = match timeout(QUERY_LIMIT, self.client.query_typed(sql, &typed)).await {
            Ok(answer) => answer.map_err(|error| DbError::from_query(&error)),
            Err(_) => Err(DbError::TimedOut),
        };
        // After a shutdown code the connection still looks open for a moment.
        if let Err(DbError::TimedOut | DbError::ConnectionLost { .. }) = answer {
            self.spent.store(true, Ordering::Relaxed);
        }
        answer
    }
}

/// Ends the task even when the server no longer answers.
impl Drop for Live {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The text in the column at `at`, counted from 0.
pub(crate) fn text(row: &Row, at: usize) -> Result<&str, DbError> {
    row.try_get(at).map_err(|error| DbError::from_query(&error))
}

/// The text in the column at `at`, or `None` when the column is empty.
pub(crate) fn maybe_text(row: &Row, at: usize) -> Result<Option<&str>, DbError> {
    row.try_get(at).map_err(|error| DbError::from_query(&error))
}

/// The bytes in the column at `at`, or `None` when the column is empty.
pub(crate) fn bytes(row: &Row, at: usize) -> Result<Option<Vec<u8>>, DbError> {
    row.try_get(at).map_err(|error| DbError::from_query(&error))
}

/// The whole number in the column at `at`, which has to be a `bigint`.
pub(crate) fn number(row: &Row, at: usize) -> Result<i64, DbError> {
    row.try_get(at).map_err(|error| DbError::from_query(&error))
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    fn options(port: u16) -> ConnectOptions {
        ConnectOptions {
            host: "127.0.0.1".to_owned(),
            port,
            name: "vms".to_owned(),
            user: "service".to_owned(),
            password: "only-for-this-test".to_owned(),
        }
    }

    #[test]
    fn the_password_is_not_printed() {
        let text = format!("{:?}", options(5432));
        assert!(text.contains("service") && text.contains("***"), "{text}");
        assert!(!text.contains("only-for-this-test"), "{text}");
    }

    #[test]
    fn a_db_can_be_shared_between_tasks() {
        fn shared<T: Clone + Send + Sync + 'static>() {}
        shared::<Db>();
    }

    #[tokio::test]
    async fn a_server_that_hangs_up_is_unreachable() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || drop(listener.accept()));
        let error = Db::connect(options(port)).await.err().unwrap();
        server.join().unwrap();
        assert!(
            matches!(&error, DbError::Unreachable { port: tried, .. } if *tried == port),
            "{error}"
        );
        assert!(!error.to_string().contains("only-for-this-test"), "{error}");
    }
}
