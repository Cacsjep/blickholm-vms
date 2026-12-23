//! The device of a driver as the pipeline gets it, with a hold on the sessions of its streams.
//! The pipeline begins only a whole camera anew; ending one session here has it make that one
//! again, and the other streams go on. Which streams the device refused is kept here, too.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use bh_driver::{
    Again, Answer, Call, Description, Device, DriverError, Health, Session, Settings, Sink,
    Transport,
};
use bh_model::error::ApiError;
use tokio::sync::Notify;

use super::lock;

pub(super) struct Sessions {
    device: Arc<dyn Device>,
    /// Where the last session of each stream sends to, by the key of the stream. The pipeline
    /// asks only for streams of the configuration, so there are no more than those.
    sinks: Mutex<BTreeMap<String, Weak<dyn Sink>>>,
    /// Why a stream could not be prepared the last time, by its key.
    refused: Mutex<BTreeMap<String, ApiError>>,
    /// Has the task of the device look at `refused` when it changed.
    nudge: Arc<Notify>,
}

impl Sessions {
    pub(super) fn new(device: Arc<dyn Device>, nudge: Arc<Notify>) -> Self {
        Self {
            device,
            sinks: Mutex::default(),
            refused: Mutex::default(),
            nudge,
        }
    }

    pub(super) fn refusal(&self, stream: &str) -> Option<ApiError> {
        lock(&self.refused).get(stream).cloned()
    }

    fn note(&self, stream: &str, failure: Option<&DriverError>) {
        let is_other = {
            let mut refused = lock(&self.refused);
            match failure {
                None => refused.remove(stream).is_some(),
                Some(why) if is_refusal(why) => {
                    let why = why.api_error();
                    let before = refused.insert(stream.to_owned(), why.clone());
                    before.as_ref() != Some(&why)
                }
                Some(_) => false,
            }
        };
        if is_other {
            self.nudge.notify_one();
        }
    }

    /// Nothing happens to a stream without a session: its next one has the new settings anyway.
    pub(super) fn end(&self, stream: &str, why: DriverError) {
        let sink = lock(&self.sinks).remove(stream);
        if let Some(sink) = sink.and_then(|sink| sink.upgrade()) {
            sink.ended(why);
        }
    }
}

/// Not when the device was only out of reach for a moment, or is tried another way next.
fn is_refusal(why: &DriverError) -> bool {
    matches!(
        why.fault().again(),
        Again::No | Again::Slow | Again::WhenSessionFree | Again::Careful | Again::AfterLock
    )
}

/// Only what is asked of a device by its connection and by the pipeline.
impl Device for Sessions {
    fn describe<'a>(&'a self, call: Call<'a>) -> Answer<'a, Description> {
        self.device.describe(call)
    }

    fn health<'a>(&'a self, call: Call<'a>) -> Answer<'a, Health> {
        self.device.health(call)
    }

    fn prepare<'a>(
        &'a self,
        call: Call<'a>,
        stream: &'a str,
        transports: &'a [Transport],
        sink: Arc<dyn Sink>,
    ) -> Answer<'a, Box<dyn Session>> {
        lock(&self.sinks).insert(stream.to_owned(), Arc::downgrade(&sink));
        Box::pin(async move {
            let prepared = self.device.prepare(call, stream, transports, sink).await;
            self.note(stream, prepared.as_ref().err());
            prepared
        })
    }

    fn settings(&self) -> Option<&dyn Settings> {
        self.device.settings()
    }
}
