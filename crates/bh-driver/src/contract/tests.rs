//! A driver without a device, to see that the traits can be fulfilled, held and called as the
//! head of the crate says.

use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use bh_media::{Codec, Format, PictureSize, StreamConfig};

use super::call::{At, Report, STEP_LIMIT, Step, StepState, first_frame_limit};
use super::connect::{Certainty, SignIn, Way};
use super::describe::{Function, Missing};
use super::optional::ClockReading;
use super::session::{KeyFrameWay, Running, StartFacts, StartTimes, StartWay, Take};
use super::*;
use crate::fault::{DriverError, Fault};

struct Fake;

impl Driver for Fake {
    fn about(&self) -> About {
        About {
            id: "fake",
            name: "Fake",
            makers: &[],
            can: &[],
        }
    }

    fn discover<'a>(
        &'a self,
        call: Call<'a>,
        _: Search,
        _: &'a (dyn Fn(Found) + Send + Sync),
    ) -> Answer<'a, ()> {
        Box::pin(async move {
            let fault = Fault::DiscoverBlocked {
                network: call.at.address.clone(),
                reason: None,
            };
            Err(DriverError::new(fault, Step::Find, call.at))
        })
    }

    fn probe<'a>(&'a self, _: Call<'a>, _: &'a Target) -> Answer<'a, Probe> {
        Box::pin(async {
            Ok(Probe::Yes {
                certainty: Certainty::Exact,
                why: "it is always there".to_owned(),
            })
        })
    }

    fn connect<'a>(&'a self, call: Call<'a>, _: &'a Target, _: &'a Known) -> Answer<'a, Connected> {
        Box::pin(async move {
            call.report.step(Step::SignIn, StepState::Running);
            Ok(Connected {
                device: Arc::new(FakeDevice),
                way: Way {
                    encrypted: true,
                    sign_in: SignIn::Digest,
                },
                certificate: None,
                warnings: Vec::new(),
            })
        })
    }
}

struct FakeDevice;

impl Device for FakeDevice {
    fn describe<'a>(&'a self, _: Call<'a>) -> Answer<'a, Description> {
        Box::pin(async { Ok(Description::default()) })
    }

    fn health<'a>(&'a self, _: Call<'a>) -> Answer<'a, Health> {
        Box::pin(async { Ok(Health::default()) })
    }

    fn prepare<'a>(
        &'a self,
        _: Call<'a>,
        _: &'a str,
        _: &'a [Transport],
        _: Arc<dyn Sink>,
    ) -> Answer<'a, Box<dyn Session>> {
        Box::pin(async { Ok(Box::new(FakeSession) as Box<dyn Session>) })
    }
}

struct FakeSession;

impl Session for FakeSession {
    fn start<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, Running> {
        let format = Format::Picture(PictureSize::new(640, 360).unwrap());
        let config = Arc::new(StreamConfig::new(Codec::H264, format, vec![]).unwrap());
        Box::pin(async move {
            Ok(Running {
                transport: Transport::Tcp,
                changed: None,
                config,
            })
        })
    }

    fn pause<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn key_frame<'a>(&'a mut self, _: Call<'a>) -> Answer<'a, KeyFrameWay> {
        Box::pin(async { Ok(KeyFrameWay::Rtcp) })
    }

    fn start_facts(&self) -> StartFacts {
        StartTimes::default().facts(StartWay::Play)
    }
}

struct NoSink;

impl Sink for NoSink {
    fn frame(&self, _: Arc<bh_media::Frame>) -> Take {
        Take::Refused
    }

    fn ended(&self, _: DriverError) {}
}

#[derive(Default)]
struct Steps(Mutex<Vec<Step>>);

impl Report for Steps {
    fn step(&self, step: Step, _: StepState) {
        self.0.lock().unwrap().push(step);
    }
}

/// The fakes never wait, so one look is enough.
fn now<T>(answer: impl Future<Output = T>) -> T {
    match pin!(answer).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("it waits"),
    }
}

#[test]
fn a_driver_is_held_as_the_head_of_the_crate_says() {
    let at = At {
        server: "rec-1".to_owned(),
        driver: "fake".to_owned(),
        address: "192.0.2.0/24".to_owned(),
        device: None,
        log: "x.log".to_owned(),
    };
    let steps = Steps::default();
    let call = Call {
        at: &at,
        limit: STEP_LIMIT,
        report: &steps,
    };
    let drivers: Vec<Box<dyn Driver>> = vec![Box::new(Fake)];
    let driver = &drivers[0];
    let own = [192, 0, 2, 1].into();
    let blocked = now(driver.discover(call, Search::Network { own }, &|_| {})).unwrap_err();
    assert_eq!(blocked.fault().code(), "driver.discover.blocked");

    let connected = now(driver.connect(call, &Target::default(), &Known::default())).unwrap();
    assert_eq!(*steps.0.lock().unwrap(), [Step::SignIn]);
    let device = Arc::clone(&connected.device);
    assert!(device.ptz().is_none() && device.settings().is_none());

    let sink = Arc::new(NoSink);
    let mut session = now(device.prepare(call, "s1", &[Transport::Tcp], sink)).unwrap();
    assert_eq!(now(session.start(call)).unwrap().transport, Transport::Tcp);
    now(session.pause(call)).unwrap();
}

#[test]
fn a_weaker_way_is_seen() {
    let way = |encrypted, sign_in| Way { encrypted, sign_in };
    let before = way(true, SignIn::Digest);
    assert!(!before.is_weaker_than(before));
    assert!(way(true, SignIn::Basic).is_weaker_than(before));
    assert!(way(false, SignIn::Digest).is_weaker_than(before));
    assert!(!before.is_weaker_than(way(false, SignIn::OnvifToken)));
}

#[test]
fn start_times_are_the_last_and_the_median_of_20() {
    let mut times = StartTimes::default();
    assert_eq!(times.facts(StartWay::Cold).usual, None);
    let ms = Duration::from_millis;
    times.add(ms(60_000));
    for time in 1..=20 {
        times.add(ms(time));
    }
    let facts = times.facts(StartWay::Play);
    assert_eq!((facts.last, facts.usual), (Some(ms(20)), Some(ms(11))));
}

#[test]
fn the_first_frame_has_twice_the_distance_and_at_least_10_seconds() {
    let seconds = Duration::from_secs;
    assert_eq!(first_frame_limit(seconds(1)), seconds(10));
    assert_eq!(first_frame_limit(seconds(60)), seconds(120));
    assert_eq!(first_frame_limit(Duration::MAX), Duration::MAX);
}

#[test]
fn a_clock_is_off_in_either_direction() {
    let at = |micros| bh_media::UtcMicros::new(micros).unwrap();
    for (device, server) in [(0, 5_000_000), (5_000_000, 0)] {
        let reading = ClockReading {
            device: at(device),
            server: at(server),
        };
        assert_eq!(reading.difference(), Duration::from_secs(5));
    }
}

#[test]
fn a_newer_firmware_is_told_apart_from_a_missing_function() {
    let missing = |function, why| Missing { function, why };
    let description = Description {
        missing: vec![
            missing(
                Function::Ptz,
                Fault::FunctionMissing {
                    function: Function::Ptz,
                },
            ),
            missing(
                Function::Events,
                Fault::FirmwareTooOld {
                    function: Function::Events,
                    needed: "11.0".to_owned(),
                    installed: None,
                },
            ),
        ],
        ..Description::default()
    };
    let functions: Vec<Function> = description
        .needs_newer_firmware()
        .map(|missing| missing.function)
        .collect();
    assert_eq!(functions, [Function::Events]);
}
