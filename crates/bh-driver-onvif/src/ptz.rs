//! Moving a camera. ONVIF moves a profile, so of each sensor one that carries PTZ is used.

use bh_driver::{Answer, Call, DriverError, Fault, Function, Preset, Ptz, PtzPosition, Step};
use bh_onvif::{Camera, Element, Failure, OPERATOR, Service, USER, element};

use crate::carried::{Carried, carried};
use crate::device::OnvifDevice;
use crate::errors::{action, error, within};
use crate::keys;

pub(crate) const SERVICE: Service = Service::Other {
    namespace: "http://www.onvif.org/ver20/ptz/wsdl",
    function: Function::Ptz,
};
const MAX_PRESETS: usize = 1000;
/// The positions we know the scale of: -1 to 1, zoom 0 to 1. Others are in degrees and the like.
const OUR_SPACE: &str = "PositionGenericSpace";

/// What moves one sensor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    pub profile: String,
    /// The axes it has. A camera may refuse a question that names another.
    turns: bool,
    zooms: bool,
}

pub(crate) async fn heads(camera: &Camera) -> Result<Vec<Head>, Failure> {
    if !camera.has(SERVICE) {
        return Ok(Vec::new());
    }
    Ok(carried(camera).await?.iter().filter_map(head).collect())
}

fn head(profile: &Carried) -> Option<Head> {
    let configuration = profile.parts.iter().find(|part| part.name == "PTZ")?;
    // The first name is spelled so in ONVIF.
    let has = |names: [&str; 2]| names.iter().any(|name| configuration.value(name).is_some());
    let turns = has([
        "DefaultAbsolutePantTiltPositionSpace",
        "DefaultContinuousPanTiltVelocitySpace",
    ]);
    let zooms = has([
        "DefaultAbsoluteZoomPositionSpace",
        "DefaultContinuousZoomVelocitySpace",
    ]);
    // One that names neither is taken to have both.
    let silent = !turns && !zooms;
    Some(Head {
        profile: profile.profile.clone(),
        turns: turns || silent,
        zooms: zooms || silent,
    })
}

impl Head {
    fn token(&self) -> String {
        element("q:ProfileToken", &self.profile)
    }

    /// `lowest` is the least zoom: 0 as a position, -1 as a speed.
    fn vector(&self, name: &str, to: PtzPosition, lowest: f32) -> String {
        let bounded = |value: f32, lowest: f32| {
            if value.is_finite() {
                value.clamp(lowest, 1.0)
            } else {
                0.0
            }
        };
        let mut inside = String::new();
        if self.turns {
            let (x, y) = (bounded(to.pan, -1.0), bounded(to.tilt, -1.0));
            inside += &format!("<tt:PanTilt x=\"{x}\" y=\"{y}\"/>");
        }
        if self.zooms {
            inside += &format!("<tt:Zoom x=\"{}\"/>", bounded(to.zoom, lowest));
        }
        format!("<q:{name}>{inside}</q:{name}>")
    }
}

/// `None` where the camera does not say it, or in a scale we do not know.
fn position(answer: &Element) -> Option<PtzPosition> {
    let position = answer.all("PTZStatus").next()?.all("Position").next()?;
    let axis = |part: &str, name: &str| -> Option<f32> {
        let part = position.all(part).next()?;
        let space = part.attribute("space");
        if space.is_some_and(|space| !space.is_empty() && !space.ends_with(OUR_SPACE)) {
            return None;
        }
        let value: f32 = part.attribute(name)?.trim().parse().ok()?;
        value.is_finite().then_some(value)
    };
    let (pan, tilt, zoom) = (
        axis("PanTilt", "x"),
        axis("PanTilt", "y"),
        axis("Zoom", "x"),
    );
    (pan.is_some() || zoom.is_some()).then(|| PtzPosition {
        pan: pan.unwrap_or_default(),
        tilt: tilt.unwrap_or_default(),
        zoom: zoom.unwrap_or_default(),
    })
}

impl OnvifDevice {
    fn head(&self, call: Call<'_>, sensor: &str) -> Result<Head, DriverError> {
        let layout = self.layout();
        let head = sensor
            .strip_prefix(keys::SENSOR)
            .and_then(|token| layout.head(token));
        head.cloned().ok_or_else(|| {
            let function = Function::Ptz;
            DriverError::new(Fault::FunctionMissing { function }, Step::InUse, call.at)
        })
    }

    /// Tells it to move; `then` whether to ask where it stands.
    async fn move_it(
        &self,
        call: Call<'_>,
        (ask, what): (&'static str, &str),
        head: &Head,
        inside: String,
        then: bool,
    ) -> Result<Option<PtzPosition>, DriverError> {
        let moving = async {
            let inside = head.token() + &inside;
            let moved = self.camera.call(SERVICE, ask, inside, OPERATOR).await;
            moved.map_err(|failure| error(action(failure, what), Step::InUse, call.at))?;
            if !then {
                return Ok(None);
            }
            // It moves, whether it says where or not.
            let status = self.camera.call(SERVICE, "GetStatus", head.token(), USER);
            Ok(status.await.ok().as_ref().and_then(position))
        };
        within(call, what, Step::InUse, moving).await
    }
}

impl Ptz for OnvifDevice {
    /// Without a position, so that a joystick is followed quickly. A camera may stop by itself
    /// after a time that is set in it: whoever drives on asks again.
    fn drive<'a>(
        &'a self,
        call: Call<'a>,
        sensor: &'a str,
        speed: PtzPosition,
    ) -> Answer<'a, Option<PtzPosition>> {
        Box::pin(async move {
            let head = self.head(call, sensor)?;
            let inside = head.vector("Velocity", speed, -1.0);
            let ask = ("ContinuousMove", "move");
            self.move_it(call, ask, &head, inside, false).await
        })
    }

    fn stop<'a>(&'a self, call: Call<'a>, sensor: &'a str) -> Answer<'a, Option<PtzPosition>> {
        Box::pin(async move {
            let head = self.head(call, sensor)?;
            let inside = element("q:PanTilt", true) + &element("q:Zoom", true);
            self.move_it(call, ("Stop", "stop"), &head, inside, true)
                .await
        })
    }

    fn go_to<'a>(
        &'a self,
        call: Call<'a>,
        sensor: &'a str,
        position: PtzPosition,
    ) -> Answer<'a, Option<PtzPosition>> {
        Box::pin(async move {
            let head = self.head(call, sensor)?;
            let inside = head.vector("Position", position, 0.0);
            let ask = ("AbsoluteMove", "go to a position");
            self.move_it(call, ask, &head, inside, true).await
        })
    }

    fn presets<'a>(&'a self, call: Call<'a>, sensor: &'a str) -> Answer<'a, Vec<Preset>> {
        let work = async move {
            let head = self.head(call, sensor)?;
            let asked = self.camera.call(SERVICE, "GetPresets", head.token(), USER);
            let answer = asked.await;
            let answer = answer.map_err(|failure| error(failure, Step::InUse, call.at))?;
            Ok(presets(&answer))
        };
        Box::pin(within(call, "GetPresets", Step::InUse, work))
    }

    fn go_to_preset<'a>(
        &'a self,
        call: Call<'a>,
        sensor: &'a str,
        preset: &'a str,
    ) -> Answer<'a, Option<PtzPosition>> {
        Box::pin(async move {
            let head = self.head(call, sensor)?;
            let inside = element("q:PresetToken", preset);
            let ask = ("GotoPreset", "go to a preset");
            self.move_it(call, ask, &head, inside, true).await
        })
    }

    fn home<'a>(&'a self, call: Call<'a>, sensor: &'a str) -> Answer<'a, Option<PtzPosition>> {
        Box::pin(async move {
            let head = self.head(call, sensor)?;
            let ask = ("GotoHomePosition", "go home");
            self.move_it(call, ask, &head, String::new(), true).await
        })
    }
}

fn presets(answer: &Element) -> Vec<Preset> {
    let presets = answer.all("Preset").take(MAX_PRESETS);
    let preset = |one: &Element| {
        let key = one.attribute("token").filter(|key| keys::is_usable(key))?;
        Some(Preset {
            key: key.to_owned(),
            name: one.value("Name").unwrap_or(key).to_owned(),
        })
    };
    presets.filter_map(preset).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(text: &str) -> Element {
        Element::parse(text.as_bytes()).unwrap()
    }

    fn head_of(inside: &str) -> Head {
        let profile = Carried {
            profile: "p1".to_owned(),
            name: "Main".to_owned(),
            parts: vec![part(&format!("<PTZ>{inside}</PTZ>"))],
        };
        head(&profile).unwrap()
    }

    #[test]
    fn only_the_axes_it_has_are_moved_and_within_their_limits() {
        let speed = PtzPosition {
            pan: -3.0,
            tilt: f32::NAN,
            zoom: -0.5,
        };
        let turns = "<DefaultContinuousPanTiltVelocitySpace>u\
                     </DefaultContinuousPanTiltVelocitySpace>";
        assert_eq!(
            head_of(turns).vector("Velocity", speed, -1.0),
            "<q:Velocity><tt:PanTilt x=\"-1\" y=\"0\"/></q:Velocity>"
        );
        assert_eq!(
            head_of("").vector("Position", speed, 0.0),
            "<q:Position><tt:PanTilt x=\"-1\" y=\"0\"/><tt:Zoom x=\"0\"/></q:Position>"
        );
    }

    #[test]
    fn a_position_counts_only_in_a_scale_we_know() {
        let status = |space: &str| {
            position(&part(&format!(
                "<r><PTZStatus><Position><PanTilt x='0.5' y='-0.25' space='{space}'/>\
                 </Position></PTZStatus></r>"
            )))
        };
        let known = PtzPosition {
            pan: 0.5,
            tilt: -0.25,
            zoom: 0.0,
        };
        assert_eq!(status(""), Some(known));
        assert_eq!(
            status("http://x/PanTiltSpaces/PositionGenericSpace"),
            Some(known)
        );
        assert_eq!(
            status("http://x/PanTiltSpaces/SphericalPositionSpace"),
            None
        );
    }

    #[test]
    fn presets_without_a_name_are_called_by_their_key() {
        let answer = part("<r><Preset token='1'><Name>Gate</Name></Preset><Preset token='2'/></r>");
        let names: Vec<String> = presets(&answer).into_iter().map(|one| one.name).collect();
        assert_eq!(names, ["Gate", "2"]);
    }
}
