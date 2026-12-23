//! Hashing and comparing passwords apart from the threads that answer requests. Each takes a lot of
//! processor and memory on purpose, so only a few run at the same time.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bh_auth::AuthError;
use bh_http::Response;
use tokio::sync::Semaphore;
use tokio::time::timeout;

const AT_ONCE: usize = 2;
const LONGEST_WAIT: Duration = Duration::from_secs(10);

/// Clones share the turns.
#[derive(Clone)]
pub(crate) struct Passwords {
    turns: Arc<Semaphore>,
}

impl Passwords {
    pub(crate) fn new() -> Self {
        Self {
            turns: Arc::new(Semaphore::new(AT_ONCE)),
        }
    }

    pub(crate) async fn hash(&self, password: String) -> Result<String, Response> {
        self.run(move || bh_auth::hash_password(&password)).await
    }

    /// Whether the password is the one of the stored hash. Without one, for a name that is not
    /// known, it is wrong after the same time, so that the time does not tell which names exist.
    pub(crate) async fn verify(
        &self,
        password: String,
        stored: Option<String>,
    ) -> Result<bool, Response> {
        self.run(move || {
            let nobodys = nobodys_hash()?;
            let hash = stored.as_deref().unwrap_or(nobodys);
            let matches = bh_auth::verify_password(&password, hash);
            Ok(matches && stored.is_some())
        })
        .await
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, AuthError> + Send + 'static,
    ) -> Result<T, Response> {
        let turn = timeout(LONGEST_WAIT, Arc::clone(&self.turns).acquire_owned()).await;
        let Ok(Ok(turn)) = turn else {
            return Err(busy());
        };
        let done = tokio::task::spawn_blocking(move || {
            // Kept in here: the work goes on when the caller goes away.
            let _turn = turn;
            work()
        });
        match done.await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(problem)) => Err(auth_failed(&problem)),
            Err(ended) => {
                bh_log::error!("Checking or hashing a password failed: {ended}");
                Err(Response::error(
                    500,
                    "session.password_check_failed",
                    "The service failed while it worked on the password: see the log of the \
                     service, then try again.",
                ))
            }
        }
    }
}

pub(crate) fn auth_failed(problem: &AuthError) -> Response {
    let why = problem.api_error();
    bh_log::error!("A sign-in could not be worked on: {}", why.error);
    Response::from_error(500, why)
}

/// Made once by the same function as every other one, so that comparing with it costs the same.
fn nobodys_hash() -> Result<&'static str, AuthError> {
    static HASH: OnceLock<String> = OnceLock::new();
    if let Some(hash) = HASH.get() {
        return Ok(hash);
    }
    let made = bh_auth::hash_password("the password of nobody")?;
    Ok(HASH.get_or_init(|| made))
}

fn busy() -> Response {
    let seconds = LONGEST_WAIT.as_secs();
    Response::error(
        503,
        "session.busy",
        format!(
            "The password was not checked, because too many others were being checked for \
             {seconds} seconds: try again in a moment."
        ),
    )
    .with_value("seconds", seconds.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_right_password_of_a_known_user_passes() {
        let passwords = Passwords::new();
        let word = || "only-for-this-test".to_owned();
        let stored = passwords.hash(word()).await.unwrap();
        let known = Some(stored);
        assert!(passwords.verify(word(), known.clone()).await.unwrap());
        assert!(!passwords.verify("other".to_owned(), known).await.unwrap());
        for given in [word(), "the password of nobody".to_owned()] {
            assert!(!passwords.verify(given, None).await.unwrap());
        }
    }
}
