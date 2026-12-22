//! Outputs (relays) and inputs. Outputs are asked of the device service, which every camera
//! has; inputs only of the one for device parts.

use std::time::Duration;

use bh_driver::{Answer, Call, DriverError, Fault, Function, OutputChange, Outputs, Part, Step};
use bh_onvif::{Camera, Element, Failure, OPERATOR, Service, USER, element};
use tokio::runtime::Handle;
use tokio::time::sleep;

use crate::device::OnvifDevice;
use crate::errors::{action, error, within};
use crate::keys;

const PARTS: Service = Service::Other {
    namespace: "http://www.onvif.org/ver10/deviceIO/wsdl",
    function: Function::Outputs,
};
const MAX_PARTS: usize = 256;
/// How often an output that must go off is told so, and how long to wait in between.
const OFF_TRIES: u32 = 5;
const OFF_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Relay {
    pub token: String,
    /// It goes off by itself, after a time that is set in the camera.
    pub returns: bool,
}

pub(crate) async fn relays(camera: &Camera) -> Result<Vec<Relay>, Failure> {
    let asked = camera.call(Service::Device, "GetRelayOutputs", String::new(), USER);
    Ok(read(&asked.await?))
}

fn read(answer: &Element) -> Vec<Relay> {
    let relays = answer.all("RelayOutputs").take(MAX_PARTS);
    let relay = |one: &Element| {
        let properties = one.all("Properties").next();
        Some(Relay {
            token: one.attribute("token")?.to_owned(),
            returns: properties.and_then(|all| all.value("Mode")) == Some("Monostable"),
        })
    };
    relays.filter_map(relay).collect()
}

/// None without the service: then the camera has no inputs either.
pub(crate) async fn inputs(camera: &Camera) -> Result<Vec<Part>, Failure> {
    if !camera.has(PARTS) {
        return Ok(Vec::new());
    }
    let asked = camera.call(PARTS, "GetDigitalInputs", String::new(), USER);
    let answer = asked.await?;
    let inputs = answer.all("DigitalInputs").take(MAX_PARTS);
    let part = |one: &Element| keys::part(keys::INPUT, one.attribute("token")?, None);
    Ok(inputs.filter_map(part).collect())
}

async fn switch(camera: &Camera, relay: &str, on: bool) -> Result<(), Failure> {
    let state = if on { "active" } else { "inactive" };
    let inside = element("q:RelayOutputToken", relay) + &element("q:LogicalState", state);
    let asked = camera.call(Service::Device, "SetRelayOutputState", inside, OPERATOR);
    asked.await.map_err(|failure| {
        let to = if on { "on" } else { "off" };
        action(failure, &format!("switch the output {relay} {to}"))
    })?;
    Ok(())
}

/// An output that is on for a pulse. It may be a door: when the call is dropped in the middle,
/// a task that ends by itself still switches it off.
struct Pulse {
    camera: Camera,
    relay: String,
    is_on: bool,
}

impl Pulse {
    async fn end(&mut self) -> Result<(), Failure> {
        let mut tries = 1;
        loop {
            match switch(&self.camera, &self.relay, false).await {
                Ok(()) => {
                    self.is_on = false;
                    return Ok(());
                }
                Err(failure) if tries >= OFF_TRIES => {
                    self.is_on = false;
                    return Err(failure);
                }
                Err(_) => {
                    tries += 1;
                    sleep(OFF_WAIT).await;
                }
            }
        }
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        let Ok(runtime) = Handle::try_current() else {
            return;
        };
        if !self.is_on {
            return;
        }
        let mut rest = Self {
            camera: self.camera.clone(),
            relay: std::mem::take(&mut self.relay),
            is_on: true,
        };
        runtime.spawn(async move {
            if let Err(failure) = rest.end().await {
                bh_log::error!(
                    "{}: the output {} may still be on: {failure}",
                    rest.camera.host(),
                    rest.relay
                );
            }
        });
    }
}

impl OnvifDevice {
    async fn set_output(
        &self,
        call: Call<'_>,
        output: &str,
        to: OutputChange,
    ) -> Result<(), DriverError> {
        let failed = |failure| error(failure, Step::InUse, call.at);
        let layout = self.layout();
        let relay = output
            .strip_prefix(keys::OUTPUT)
            .and_then(|token| layout.relays.iter().find(|relay| relay.token == token));
        let Some(relay) = relay else {
            let fault = Fault::ActionRefused {
                action: format!("switch the output {output}"),
                reason: Some("the device has no such output".to_owned()),
            };
            return Err(DriverError::new(fault, Step::InUse, call.at));
        };
        let set = |on| async move {
            let switching = async {
                let done = switch(&self.camera, &relay.token, on).await;
                done.map_err(failed)
            };
            within(call, "to switch an output", Step::InUse, switching).await
        };
        match to {
            OutputChange::On => set(true).await,
            OutputChange::Off => set(false).await,
            // The camera ends it itself, after the time that is set in it.
            OutputChange::Pulse(_) if relay.returns => set(true).await,
            OutputChange::Pulse(time) => {
                // Also when the answer is lost the output may be on.
                let mut pulse = Pulse {
                    camera: self.camera.clone(),
                    relay: relay.token.clone(),
                    is_on: true,
                };
                set(true).await?;
                sleep(time).await;
                pulse.end().await.map_err(failed)
            }
        }
    }
}

impl Outputs for OnvifDevice {
    /// The limit of the call holds for switching. The time of a pulse comes on top.
    fn set<'a>(&'a self, call: Call<'a>, output: &'a str, to: OutputChange) -> Answer<'a, ()> {
        Box::pin(self.set_output(call, output, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_that_returns_by_itself_is_known() {
        let answer = Element::parse(
            b"<r><RelayOutputs token='1'><Properties><Mode>Monostable</Mode></Properties>\
              </RelayOutputs><RelayOutputs token='2'><Properties><Mode>Bistable</Mode>\
              </Properties></RelayOutputs><RelayOutputs/></r>",
        );
        let relay = |token: &str, returns| Relay {
            token: token.to_owned(),
            returns,
        };
        assert_eq!(
            read(&answer.unwrap()),
            [relay("1", true), relay("2", false)]
        );
    }
}
