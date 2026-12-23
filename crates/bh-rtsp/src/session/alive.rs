//! Signs of life to the camera, and what it says between the packets.

use bh_driver::Fault;
use bh_rtp::rtcp;
use bh_rtsp_wire::message::{Message, Start};
use tokio::time::Instant;

use super::actor::{Actor, State};

/// A sign of life the camera has not answered yet.
pub(super) struct Waiting {
    cseq: u32,
    pub since: Instant,
    /// How often it went out signed.
    signed: u32,
}

impl Actor {
    /// Tells the camera that we are still here. While the stream runs, a receiver report goes
    /// along, because some cameras wait for that instead.
    pub async fn stay_alive(&mut self, signed: u32) -> Result<(), Fault> {
        let cseq = self.link.stay_alive().await?;
        // The time counts from the first one that was not answered.
        let since = self
            .waiting
            .as_ref()
            .map_or_else(Instant::now, |waiting| waiting.since);
        self.waiting = Some(Waiting {
            cseq,
            since,
            signed,
        });
        if let State::Playing(_) = self.state {
            self.report().await?;
        }
        Ok(())
    }

    /// Tells the camera how well its stream arrives.
    pub async fn report(&mut self) -> Result<(), Fault> {
        let Some(source) = self.delivery.source else {
            return Ok(());
        };
        let report = rtcp::report(source, self.delivery.numbers());
        self.link.send_report(&report).await
    }

    pub async fn message(&mut self, message: &Message) -> Result<(), Fault> {
        if let Start::Question { method } = &message.start {
            self.link.connection.reply(method, message.cseq()).await?;
            if method == "TEARDOWN" {
                return Err(self.link_ended("it closed the session"));
            }
            return Ok(());
        }
        let answers = |waiting: &mut Waiting| message.cseq().is_none_or(|c| c == waiting.cseq);
        let Some(mut waiting) = self.waiting.take_if(answers) else {
            return Ok(());
        };
        let connection = &mut self.link.connection;
        if connection.is_to_be_repeated(message, &mut waiting.signed)? {
            return self.stay_alive(waiting.signed).await;
        }
        match message.status() {
            454 => Err(self.link_ended("it no longer knows the session")),
            status if status >= 400 && self.link.get_parameter => {
                self.link.get_parameter = false;
                self.stay_alive(0).await
            }
            // Any other answer is a sign of life, too.
            _ => Ok(()),
        }
    }

    fn link_ended(&self, reason: &str) -> Fault {
        Fault::StreamEnded {
            stream: self.shared.target.stream.clone(),
            reason: Some(reason.to_owned()),
        }
    }
}
