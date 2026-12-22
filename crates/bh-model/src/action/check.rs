//! Whether a request fits the constant of its action. What passes here has the described names,
//! forms and limits; whether a named thing exists is asked later, at the database.

use super::{Action, InputError, Inputs, Target, Targets, Type, Value};
use crate::error::shown;
use crate::id::{Kind, is_uuid};
use crate::registration::check_address;

/// How many things one action may be done to.
pub const MAX_TARGETS: usize = 10_000;

impl Action {
    /// An input that is not described is refused, so that a forgotten one never works by
    /// accident. A needed text that is empty counts as missing.
    pub fn check(&self, with: &Inputs) -> Result<(), InputError> {
        let is_known = |name: &str| self.inputs.iter().any(|input| input.name == name);
        if let Some(name) = with.keys().find(|name| !is_known(name)) {
            let known: Vec<&str> = self.inputs.iter().map(|input| input.name).collect();
            return Err(InputError::Unknown {
                input: shown(name),
                known: known.join(", "),
            });
        }
        for input in self.inputs {
            let given = with
                .get(input.name)
                .filter(|value| !(input.needed && is_empty_text(value)));
            match given {
                Some(value) => input.takes.check(input.name, value)?,
                None if input.needed => return Err(InputError::Missing { input: input.name }),
                None => {}
            }
        }
        Ok(())
    }

    /// Whether there are as many targets as the action takes, and whether each id has the form
    /// of one.
    pub fn check_targets(&self, targets: Option<&Targets>) -> Result<(), InputError> {
        let kind = match self.target {
            Target::None if targets.is_some() => return Err(InputError::NoTargetsTaken),
            Target::None => return Ok(()),
            Target::One(kind) | Target::Many(kind) => kind,
        };
        let is_one = matches!(self.target, Target::One(_));
        match targets {
            None => Err(InputError::TargetsMissing { kind }),
            Some(Targets::Ids(ids)) if ids.is_empty() => Err(InputError::TargetsMissing { kind }),
            Some(Targets::Ids(ids)) if is_one && ids.len() != 1 => {
                Err(InputError::NotOneTarget { kind })
            }
            Some(Targets::Ids(ids)) => check_ids(kind, ids),
            Some(Targets::Where(_)) if is_one => Err(InputError::NotOneTarget { kind }),
            Some(Targets::Where(selection)) if selection.is_empty() => {
                Err(InputError::TargetsMissing { kind })
            }
            Some(Targets::Where(_)) => Ok(()),
        }
    }
}

fn check_ids(kind: Kind, ids: &[String]) -> Result<(), InputError> {
    if ids.len() > MAX_TARGETS {
        return Err(InputError::TooManyTargets { most: MAX_TARGETS });
    }
    match ids.iter().find(|id| !is_uuid(id)) {
        Some(id) => Err(InputError::BadTarget {
            kind,
            given: shown(id),
        }),
        None => Ok(()),
    }
}

fn is_empty_text(value: &Value) -> bool {
    matches!(value, Value::Text(text) if text.is_empty())
}

impl Type {
    fn check(&self, input: &'static str, value: &Value) -> Result<(), InputError> {
        match (self, value) {
            (Self::Text { longest }, Value::Text(text)) => {
                check_length(input, text, *longest)?;
                let is_bad = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t');
                if text.contains(is_bad) {
                    return Err(InputError::ControlCharacter { input });
                }
                Ok(())
            }
            (Self::Secret { longest }, Value::Text(text)) => check_length(input, text, *longest),
            (
                Self::Whole {
                    least,
                    most,
                    step,
                    unit,
                },
                Value::Whole(number),
            ) => {
                if !(least..=most).contains(&number) {
                    return Err(out_of_range(input, number, least, most, unit));
                }
                // In i128, because the distance of two i64 can be larger than an i64.
                let above = i128::from(*number) - i128::from(*least);
                if *step > 1 && above % i128::from(*step) != 0 {
                    return Err(InputError::OffStep {
                        input,
                        given: with_unit(number, unit),
                        least: with_unit(least, unit),
                        step: with_unit(step, unit),
                    });
                }
                Ok(())
            }
            (
                Self::Decimal {
                    least, most, unit, ..
                },
                Value::Whole(_) | Value::Decimal(_),
            ) => {
                let number = match value {
                    Value::Whole(number) => *number as f64,
                    Value::Decimal(number) => *number,
                    _ => f64::NAN,
                };
                // What is not a number lies in no range.
                if (*least..=*most).contains(&number) {
                    Ok(())
                } else {
                    Err(out_of_range(input, &number, least, most, unit))
                }
            }
            (Self::Choice(choices), Value::Text(text)) => {
                if choices.contains(&text.as_str()) {
                    return Ok(());
                }
                Err(InputError::NotAChoice {
                    input,
                    given: shown(text),
                    choices: choices.join(", "),
                })
            }
            (Self::YesNo, Value::YesNo(_)) => Ok(()),
            (Self::Address, Value::Text(text)) => {
                check_address(text).map_err(|broken| InputError::BadAddress {
                    input,
                    said: broken.to_string(),
                })
            }
            (Self::Id(kind), Value::Text(text)) => {
                if is_uuid(text) {
                    return Ok(());
                }
                Err(InputError::BadId {
                    input,
                    kind: *kind,
                    given: shown(text),
                })
            }
            (Self::List { of, most }, Value::List(items)) => {
                if items.len() > *most {
                    return Err(InputError::TooManyInList { input, most: *most });
                }
                items.iter().try_for_each(|item| of.check(input, item))
            }
            _ => Err(InputError::WrongType {
                input,
                wanted: self.wanted(),
            }),
        }
    }

    fn wanted(&self) -> &'static str {
        match self {
            Self::Text { .. } | Self::Secret { .. } => "a text",
            Self::Whole { .. } => "a whole number",
            Self::Decimal { .. } => "a number",
            Self::Choice(_) => "one of its choices, as a text",
            Self::YesNo => "true or false",
            Self::Address => "an address, as a text such as 192.0.2.10:8443",
            Self::Id(_) => "an id, as a text",
            Self::List { .. } => "a list",
        }
    }
}

fn check_length(input: &'static str, text: &str, longest: usize) -> Result<(), InputError> {
    if text.chars().count() > longest {
        return Err(InputError::TooLong {
            input,
            most: longest,
        });
    }
    Ok(())
}

fn out_of_range<T: ToString>(
    input: &'static str,
    given: &T,
    least: &T,
    most: &T,
    unit: &str,
) -> InputError {
    InputError::OutOfRange {
        input,
        given: with_unit(given, unit),
        least: with_unit(least, unit),
        most: with_unit(most, unit),
    }
}

/// A number from outside can have hundreds of digits.
fn with_unit<T: ToString>(number: &T, unit: &str) -> String {
    let number = shown(&number.to_string());
    if unit.is_empty() {
        number
    } else {
        format!("{number} {unit}")
    }
}
