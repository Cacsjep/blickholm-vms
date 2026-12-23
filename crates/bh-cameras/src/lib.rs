//! What a recording server has to know to work with cameras through their drivers, apart from the
//! connections and streams that it holds itself: what a driver says of a device in the words of
//! the data model (`seen`), stream profiles for a new device (`profiles`), what a person wishes of
//! them (`wishes`), when a device that failed is tried again (`retry`), a hold on the sessions of
//! a device (`sessions`), and the search for new cameras (`search`). It may use the crates below
//! it, `serde` and `tokio`, and names no driver: it is given them. `testing` is for tests only.

pub mod profiles;
pub mod retry;
pub mod search;
pub mod seen;
pub mod sessions;
pub mod testing;
pub mod wishes;

use std::sync::{Mutex, MutexGuard, PoisonError};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
