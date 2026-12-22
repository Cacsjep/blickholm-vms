//! A stream that is ready or runs, with its measured start times.

use bh_driver::{
    Answer, Call, KeyFrameWay, Running, Session, StartFacts, StartTimes, Step, StepState,
};

use crate::within;

pub(crate) struct RtspSession {
    session: bh_rtsp::Session,
    times: StartTimes,
}

impl RtspSession {
    pub fn new(session: bh_rtsp::Session) -> Self {
        Self {
            session,
            times: StartTimes::default(),
        }
    }
}

impl Session for RtspSession {
    fn start<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, Running> {
        Box::pin(async move {
            call.report.step(Step::FirstFrame, StepState::Running);
            let starting = self.session.start(call.limit);
            let started = within(call, "PLAY", Step::FirstFrame, starting).await?;
            self.times.add(started.first_frame);
            let millis = started.first_frame.as_millis().to_string();
            let in_use = self.session.transport();
            let transport = in_use.transport.named();
            let found = vec![
                ("milliseconds", millis),
                ("transport", transport.to_string()),
            ];
            call.report.step(Step::FirstFrame, StepState::Done(found));
            Ok(Running {
                transport,
                changed: in_use.changed,
                config: started.config,
            })
        })
    }

    fn pause<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, ()> {
        Box::pin(within(call, "PAUSE", Step::InUse, self.session.pause()))
    }

    fn key_frame<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, KeyFrameWay> {
        Box::pin(async move {
            let asking = self.session.key_frame();
            within(call, "a key frame", Step::InUse, asking).await?;
            Ok(KeyFrameWay::Rtcp)
        })
    }

    fn start_facts(&self) -> StartFacts {
        self.times.facts(self.session.start_way())
    }
}
