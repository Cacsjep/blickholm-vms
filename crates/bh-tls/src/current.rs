//! The configuration in use, exchangeable while connections run.

use std::sync::{Arc, PoisonError, RwLock};

/// Clones share the value. The lock is held only to copy or swap the pointer, never across an
/// `.await`; a poisoned one is used on, because a pointer cannot be half written.
#[derive(Clone)]
pub(crate) struct Current<T> {
    value: Arc<RwLock<Arc<T>>>,
}

impl<T> Current<T> {
    pub(crate) fn new(value: T) -> Self {
        Self {
            value: Arc::new(RwLock::new(Arc::new(value))),
        }
    }

    pub(crate) fn get(&self) -> Arc<T> {
        let value = self.value.read().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(&value)
    }

    pub(crate) fn set(&self, value: T) {
        let value = Arc::new(value);
        *self.value.write().unwrap_or_else(PoisonError::into_inner) = value;
    }
}
