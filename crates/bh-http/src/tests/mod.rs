//! Whole conversations over real channels.

mod https;
mod local;
mod ws;

use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Note {
    text: String,
    number: u32,
}

fn note(number: u32) -> Note {
    Note {
        text: "Grüße".to_owned(),
        number,
    }
}

/// Differs for every test and every run at the same time.
pub(crate) fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        "bh-http-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
