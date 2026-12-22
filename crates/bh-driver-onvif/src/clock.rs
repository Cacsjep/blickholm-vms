//! The clock of the camera.

use bh_driver::{Answer, Call, Clock, ClockReading, DriverError, Fault, Step};
use bh_media::UtcMicros;
use bh_onvif::{Failure, Service, USER, element};

use crate::device::OnvifDevice;
use crate::errors::{error, within};

/// Only this level may set the clock.
const ADMINISTRATOR: &str = "Administrator";

impl OnvifDevice {
    async fn set_clock(&self, call: Call<'_>, to: UtcMicros) -> Result<(), DriverError> {
        let failed = |failure: Failure| error(failure, Step::InUse, call.at);
        let asked = self
            .camera
            .call(Service::Device, "GetSystemDateAndTime", String::new(), USER);
        let answer = asked.await.map_err(failed)?;
        let now = answer.all("SystemDateAndTime").next();
        let value = |name| now.and_then(|now| now.value(name));
        // Setting it by hand would switch NTP off, and the clock would drift from then on.
        if value("DateTimeType") == Some("NTP") {
            let fault = Fault::SettingConflict {
                setting: "clock".to_owned(),
                other: "NTP".to_owned(),
            };
            return Err(DriverError::new(fault, Step::InUse, call.at));
        }
        let inside = inside(to, value("DaylightSavings").unwrap_or("false"));
        let asked = self.camera.call(
            Service::Device,
            "SetSystemDateAndTime",
            inside,
            ADMINISTRATOR,
        );
        asked.await.map_err(failed)?;
        Ok(())
    }
}

/// The time zone is left out, so the camera keeps its own.
fn inside(to: UtcMicros, daylight: &str) -> String {
    let text = to.to_string();
    let mut numbers = text
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse::<u32>().ok());
    let mut part = |names: [&str; 3]| -> String {
        let named = names.map(|name| element(name, numbers.next().unwrap_or_default()));
        named.concat()
    };
    // Written year first; ONVIF wants the time before the date.
    let date = part(["tt:Year", "tt:Month", "tt:Day"]);
    let time = part(["tt:Hour", "tt:Minute", "tt:Second"]);
    element("q:DateTimeType", "Manual")
        + &element("q:DaylightSavings", daylight)
        + &format!(
            "<q:UTCDateTime><tt:Time>{time}</tt:Time><tt:Date>{date}</tt:Date></q:UTCDateTime>"
        )
}

impl Clock for OnvifDevice {
    fn read<'a>(&'a self, call: Call<'a>) -> Answer<'a, ClockReading> {
        let work = async move {
            let clock = self.camera.clock().await;
            let clock = clock.map_err(|failure| error(failure, Step::InUse, call.at))?;
            clock.ok_or_else(|| {
                let fault = Fault::AnswerNotUnderstood {
                    asked: "GetSystemDateAndTime".to_owned(),
                    answer: "it holds no time in UTC".to_owned(),
                };
                DriverError::new(fault, Step::InUse, call.at)
            })
        };
        Box::pin(within(call, "GetSystemDateAndTime", Step::InUse, work))
    }

    fn set<'a>(&'a self, call: Call<'a>, to: UtcMicros) -> Answer<'a, ()> {
        let work = self.set_clock(call, to);
        Box::pin(within(call, "SetSystemDateAndTime", Step::InUse, work))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_in_its_parts() {
        // 2001-09-09T01:46:40Z
        let time = UtcMicros::new(1_000_000_000_000_000).unwrap();
        assert_eq!(
            inside(time, "true"),
            "<q:DateTimeType>Manual</q:DateTimeType><q:DaylightSavings>true</q:DaylightSavings>\
             <q:UTCDateTime><tt:Time><tt:Hour>1</tt:Hour><tt:Minute>46</tt:Minute>\
             <tt:Second>40</tt:Second></tt:Time><tt:Date><tt:Year>2001</tt:Year>\
             <tt:Month>9</tt:Month><tt:Day>9</tt:Day></tt:Date></q:UTCDateTime>"
        );
    }
}
