//! What every setting goes through, in every driver: a typed value is compared with what is
//! allowed.

use crate::contract::settings::{Allowed, Setting, SettingValue};
use crate::fault::Fault;

/// One without a unit that restarts nothing.
pub fn setting(key: &str, value: SettingValue, allowed: Allowed) -> Setting {
    Setting {
        key: key.to_owned(),
        value,
        allowed,
        unit: None,
        restarts: false,
    }
}

/// Both ends are included.
pub fn range(min: f64, max: f64, step: Option<f64>) -> Allowed {
    Allowed::Range { min, max, step }
}

/// As it stands in a fault.
pub fn shown(value: &SettingValue) -> String {
    match value {
        SettingValue::Switch(true) => "on".to_owned(),
        SettingValue::Switch(false) => "off".to_owned(),
        SettingValue::Whole(number) => number.to_string(),
        SettingValue::Decimal(number) => number.to_string(),
        SettingValue::Text(text) => text.clone(),
    }
}

/// A fault shows only so many letters of a value.
const MAX_LIST: usize = 160;

/// As many as fit, each whole, and how many are left out.
fn list(values: &[SettingValue]) -> String {
    let mut text = String::new();
    for (place, value) in values.iter().enumerate() {
        let value = shown(value);
        if text.len().saturating_add(value.len()) > MAX_LIST {
            let left = values.len().saturating_sub(place);
            return format!("{text} and {left} more");
        }
        if place > 0 {
            text.push_str(", ");
        }
        text.push_str(&value);
    }
    text
}

/// Devices round what they are told, so two decimals count as one when they are close.
pub fn is_same(one: &SettingValue, other: &SettingValue) -> bool {
    match (one, other) {
        (SettingValue::Decimal(one), SettingValue::Decimal(other)) => (one - other).abs() < 0.01,
        (one, other) => one == other,
    }
}

/// Whether the device would take the value, as far as it says so.
pub fn check(setting: &Setting, value: &SettingValue) -> Result<(), Fault> {
    let same_kind = std::mem::discriminant(&setting.value) == std::mem::discriminant(value);
    let number = match value {
        SettingValue::Whole(number) => Some(*number as f64),
        SettingValue::Decimal(number) => Some(*number),
        _ => None,
    };
    let fits = match &setting.allowed {
        Allowed::Any => number.is_none_or(f64::is_finite),
        Allowed::Range { min, max, .. } => {
            number.is_some_and(|number| (*min..=*max).contains(&number))
        }
        Allowed::OneOf(values) => values.iter().any(|one| is_same(one, value)),
    };
    if same_kind && fits {
        return Ok(());
    }
    Err(Fault::SettingOutOfRange {
        setting: setting.key.clone(),
        value: shown(value),
        allowed: match (&setting.allowed, &setting.value) {
            (Allowed::Range { min, max, .. }, _) => format!("{min} to {max}"),
            (Allowed::OneOf(values), _) => list(values),
            (Allowed::Any, SettingValue::Switch(_)) => "on, off".to_owned(),
            (Allowed::Any, SettingValue::Text(_)) => "a text".to_owned(),
            (Allowed::Any, _) => "a number".to_owned(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_checked_against_kind_and_limits() {
        let gop = setting(
            "stream.gop",
            SettingValue::Whole(25),
            range(1.0, 60.0, None),
        );
        assert_eq!(check(&gop, &SettingValue::Whole(60)), Ok(()));
        for bad in [SettingValue::Whole(61), SettingValue::Decimal(25.0)] {
            assert_eq!(
                check(&gop, &bad).unwrap_err().code(),
                "driver.setting.out_of_range"
            );
        }
        let rates = [12.5, 25.0].map(SettingValue::Decimal).to_vec();
        let rate = setting(
            "stream.rate",
            SettingValue::Decimal(25.0),
            Allowed::OneOf(rates),
        );
        assert_eq!(check(&rate, &SettingValue::Decimal(12.501)), Ok(()));
        assert_eq!(
            check(&rate, &SettingValue::Decimal(13.0)),
            Err(Fault::SettingOutOfRange {
                setting: "stream.rate".to_owned(),
                value: "13".to_owned(),
                allowed: "12.5, 25".to_owned(),
            })
        );
        let many = (100..150).map(|side| SettingValue::Text(format!("{side}x{side}")));
        let said = list(&many.collect::<Vec<_>>());
        assert!(said.starts_with("100x100, 101x101, ") && said.ends_with(" more"));
        assert!(said.len() < 200);
        let free = setting("x", SettingValue::Decimal(1.0), Allowed::Any);
        assert!(check(&free, &SettingValue::Decimal(f64::NAN)).is_err());
    }
}
