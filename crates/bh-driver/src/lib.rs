//! What every camera driver fulfils and what all of them share: the traits, the list of
//! everything that can go wrong with its sentences, and digest sign-in. It may use `bh-model`,
//! `bh-media`, `bh-log` and `ring`, and no network, file or async runtime.
//!
//! A program holds a driver as `Box<dyn Driver>` in its list and a connected device as
//! `Arc<dyn Device>`. The async methods return a boxed standard future ([`Answer`]), because a
//! trait with `async fn` cannot be used behind `dyn`. Dropping the future cancels the call.

mod contract;
mod digest;
mod fault;
mod translate;
pub mod values;

pub use contract::call::{
    Answer, At, CONNECT_LIMIT, Call, Report, STEP_LIMIT, Step, StepState, first_frame_limit,
};
pub use contract::connect::{Certainty, Connected, Known, Login, Probe, SignIn, Target, Way};
pub use contract::describe::{
    Description, Function, Health, Missing, Part, Sensor, StreamFacts, StreamRole,
};
pub use contract::discover::{About, Found, HowFound, Search};
pub use contract::optional::{
    Clock, ClockReading, DeviceEvent, EventKind, EventSink, EventState, Events, OutputChange,
    Outputs, Preset, Ptz, PtzPosition, RecordingSink, Recordings, Span, Talk,
};
pub use contract::session::{
    KeyFrameWay, Running, Session, Sink, StartFacts, StartTimes, StartWay, Take, Transport,
};
pub use contract::settings::{
    Allowed, Changed, ProfileMade, ProfilesMade, Setting, SettingValue, Settings, WantedProfiles,
    WantedStream,
};
pub use contract::{Device, Driver};
pub use digest::{Algorithm, Challenge, DigestSession, Offers, offers};
pub use fault::{Again, DriverError, Fault, Warning};
pub use translate::{connect_fault, io_fault, status_fault};
