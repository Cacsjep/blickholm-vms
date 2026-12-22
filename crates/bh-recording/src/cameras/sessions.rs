//! The device of a driver as the pipeline gets it, with a hold on the sessions of its streams.
//! The pipeline begins only a whole camera anew; ending one session here has it make that one
//! again, and the other streams go on.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use bh_driver::{
    Answer, Call, Description, Device, DriverError, Health, Session, Settings, Sink, Transport,
};

use super::lock;

pub(super) struct Sessions {
    device: Arc<dyn Device>,
    /// Where the last session of each stream sends to, by the key of the stream. The pipeline
    /// asks only for streams of the configuration, so there are no more than those.
    sinks: Mutex<BTreeMap<String, Weak<dyn Sink>>>,
}

impl Sessions {
    pub(super) fn new(device: Arc<dyn Device>) -> Self {
        Self {
            device,
            sinks: Mutex::default(),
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
        self.device.prepare(call, stream, transports, sink)
    }

    fn settings(&self) -> Option<&dyn Settings> {
        self.device.settings()
    }
}
