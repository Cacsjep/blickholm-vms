//! Bodies made from a constant. The type a handler reads its inputs into has to take both, or
//! the constant and the code do not say the same.

use super::{Action, Inputs, Type, Value};

/// Which inputs an example holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Example {
    AllInputs,
    OnlyNeeded,
}

impl Action {
    /// Values that pass [`Action::check`], as long as the limits in the constant make sense.
    pub fn example(&self, which: Example) -> Inputs {
        self.inputs
            .iter()
            .filter(|input| input.needed || which == Example::AllInputs)
            .map(|input| (input.name.to_owned(), input.takes.example()))
            .collect()
    }
}

impl Type {
    fn example(&self) -> Value {
        match self {
            Self::Text { longest } | Self::Secret { longest } => {
                Value::Text("example".chars().take(*longest).collect())
            }
            Self::Whole { least, .. } => Value::Whole(*least),
            Self::Decimal { least, .. } => Value::Decimal(*least),
            Self::Choice(choices) => {
                Value::Text(choices.first().copied().unwrap_or_default().to_owned())
            }
            Self::YesNo => Value::YesNo(true),
            Self::Address => Value::Text("192.0.2.10:8443".to_owned()),
            Self::Id(_) => Value::Text("00000000-0000-4000-8000-000000000000".to_owned()),
            Self::List { of, most } => {
                Value::List((0..*most).take(1).map(|_| of.example()).collect())
            }
        }
    }
}
