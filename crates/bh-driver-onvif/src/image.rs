//! The settings of the picture of a sensor, by the Imaging service.

use bh_driver::{Allowed, Function, Setting, SettingValue};
use bh_onvif::{Camera, Element, Failure, OPERATOR, Service, USER, element};

use bh_driver::values::{range, setting};

const SERVICE: Service = Service::Other {
    namespace: "http://www.onvif.org/ver20/imaging/wsdl",
    function: Function::Settings,
};
const IR_CUT: &str = "image.ir_cut_filter";

/// Our key and the name in ONVIF.
static NUMBERS: [(&str, &str); 4] = [
    ("image.brightness", "Brightness"),
    ("image.contrast", "Contrast"),
    ("image.saturation", "ColorSaturation"),
    ("image.sharpness", "Sharpness"),
];
/// Each is on or off and may have a level.
static SWITCHES: [(&str, &str); 2] = [
    ("image.wide_dynamic_range", "WideDynamicRange"),
    ("image.backlight_compensation", "BacklightCompensation"),
];

/// As the camera has them now, and what it allows.
#[derive(Debug, Clone, Default)]
pub(crate) struct Image {
    now: Element,
    options: Element,
}

/// `None`: the camera has no such service.
pub(crate) async fn read(camera: &Camera, sensor: &str) -> Result<Option<Image>, Failure> {
    if !camera.has(SERVICE) {
        return Ok(None);
    }
    let inside = element("q:VideoSourceToken", sensor);
    let now = camera
        .call(SERVICE, "GetImagingSettings", inside.clone(), USER)
        .await?;
    let options = camera.call(SERVICE, "GetOptions", inside, USER).await?;
    let first = |answer: &Element, name: &str| answer.all(name).next().cloned();
    Ok(Some(Image {
        now: first(&now, "ImagingSettings").unwrap_or_default(),
        options: first(&options, "ImagingOptions").unwrap_or_default(),
    }))
}

/// Only what is in `inside` changes; ONVIF keeps the rest.
pub(crate) async fn write(camera: &Camera, sensor: &str, inside: &str) -> Result<(), Failure> {
    let inside = element("q:VideoSourceToken", sensor)
        + &format!("<q:ImagingSettings>{inside}</q:ImagingSettings>")
        + &element("q:ForcePersistence", true);
    camera
        .call(SERVICE, "SetImagingSettings", inside, OPERATOR)
        .await?;
    Ok(())
}

impl Image {
    /// Only what the camera both has and lets us change.
    pub fn settings(&self) -> Vec<Setting> {
        let mut settings = Vec::new();
        for (key, name) in &NUMBERS {
            settings.extend(self.number(key, name));
        }
        for (key, name) in &SWITCHES {
            settings.extend(self.switch(key, name));
        }
        let filter = |mode: &str| SettingValue::Text(mode.trim().to_ascii_lowercase());
        let modes = self.options.all("IrCutFilterModes");
        let modes: Vec<SettingValue> = modes
            .filter_map(|one| Some(filter(one.text.as_ref()?)))
            .collect();
        if let (Some(now), false) = (self.now.value("IrCutFilter"), modes.is_empty()) {
            settings.push(setting(IR_CUT, filter(now), Allowed::OneOf(modes)));
        }
        settings
    }

    fn number(&self, key: &str, name: &str) -> Option<Setting> {
        let read = |text: Option<&str>| text?.trim().parse::<f64>().ok().filter(|n| n.is_finite());
        let limits = self.options.all(name).next()?;
        let (min, max) = (read(limits.value("Min"))?, read(limits.value("Max"))?);
        let now = SettingValue::Decimal(read(self.now.value(name))?);
        Some(setting(key, now, range(min, max, None)))
    }

    fn switch(&self, key: &str, name: &str) -> Option<Setting> {
        let modes = self.options.all(name).next()?.all("Mode");
        let modes = modes.filter_map(|one| one.text.as_deref()).map(is_on);
        let now = is_on(self.now.all(name).next()?.value("Mode")?);
        let modes = modes.map(SettingValue::Switch).collect();
        Some(setting(
            key,
            SettingValue::Switch(now),
            Allowed::OneOf(modes),
        ))
    }

    /// The part of the question that changes one setting. `None`: it is no value for this key.
    pub fn change(&self, key: &str, value: &SettingValue) -> Option<String> {
        let find = |list: &[(&str, &'static str)]| {
            list.iter()
                .find(|(ours, _)| *ours == key)
                .map(|(_, name)| *name)
        };
        match value {
            SettingValue::Decimal(number) => {
                Some(element(&format!("tt:{}", find(&NUMBERS)?), number))
            }
            SettingValue::Switch(on) => {
                let name = find(&SWITCHES)?;
                let mut inside = element("tt:Mode", if *on { "ON" } else { "OFF" });
                let level = self.now.all(name).next().and_then(|now| now.value("Level"));
                inside.extend(level.map(|level| element("tt:Level", level)));
                Some(format!("<tt:{name}>{inside}</tt:{name}>"))
            }
            SettingValue::Text(mode) if key == IR_CUT => {
                Some(element("tt:IrCutFilter", mode.to_ascii_uppercase()))
            }
            _ => None,
        }
    }
}

fn is_on(mode: &str) -> bool {
    mode.trim().eq_ignore_ascii_case("ON")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_camera_has_is_read_and_written() {
        let part = |text: &str| Element::parse(text.as_bytes()).unwrap();
        let image = Image {
            now: part(
                "<s><Brightness>50</Brightness><Contrast>5</Contrast><IrCutFilter>AUTO\
                 </IrCutFilter><WideDynamicRange><Mode>OFF</Mode><Level>7</Level>\
                 </WideDynamicRange></s>",
            ),
            options: part(
                "<o><Brightness><Min>0</Min><Max>100</Max></Brightness><IrCutFilterModes>ON\
                 </IrCutFilterModes><IrCutFilterModes>AUTO</IrCutFilterModes>\
                 <WideDynamicRange><Mode>ON</Mode><Mode>OFF</Mode></WideDynamicRange></o>",
            ),
        };
        let settings = image.settings();
        let keys: Vec<&str> = settings.iter().map(|one| one.key.as_str()).collect();
        assert_eq!(
            keys,
            ["image.brightness", "image.wide_dynamic_range", IR_CUT]
        );
        assert_eq!(settings[0].value, SettingValue::Decimal(50.0));
        assert_eq!(settings[0].allowed, range(0.0, 100.0, None));
        let change = |key: &str, value| image.change(key, &value);
        assert_eq!(
            change("image.brightness", SettingValue::Decimal(40.5)).unwrap(),
            "<tt:Brightness>40.5</tt:Brightness>"
        );
        assert_eq!(
            change("image.wide_dynamic_range", SettingValue::Switch(true)).unwrap(),
            "<tt:WideDynamicRange><tt:Mode>ON</tt:Mode><tt:Level>7</tt:Level></tt:WideDynamicRange>"
        );
        assert_eq!(
            change(IR_CUT, SettingValue::Text("on".to_owned())).unwrap(),
            "<tt:IrCutFilter>ON</tt:IrCutFilter>"
        );
        assert_eq!(change("image.odd", SettingValue::Switch(true)), None);
    }
}
