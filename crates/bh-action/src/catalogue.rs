//! The list of all actions with their handlers. What is wrong with an action shows when it is
//! added, at the start of the service and in the test that builds it, never at a request.

use std::collections::BTreeMap;
use std::fmt;

use bh_model::access::{Held, Scope, may};
use bh_model::action::{Action, Example, InputError, Runs, Target};
use bh_model::error::{ApiError, is_code};
use serde::de::DeserializeOwned;

use crate::fields::names_of;
use crate::handler::{Prepare, erase};
use crate::{Caller, Done, Order};

#[derive(Default)]
pub struct Catalogue {
    entries: BTreeMap<&'static str, Registered>,
}

pub(crate) struct Registered {
    pub action: Action,
    pub prepare: Prepare,
    pub is_for_people: bool,
}

impl Catalogue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an action. The handler is an async function or closure from [`Order`] to
    /// `Result<Done, ApiError>`; it brings what it needs of the service with it. `I` is a plain
    /// struct whose fields have the names of the inputs, an `Option` for each that is not
    /// needed; [`crate::NoInputs`] when there are none.
    pub fn register<I, H, Fut>(&mut self, action: Action, handler: H) -> Result<(), CatalogueError>
    where
        I: DeserializeOwned + Send + Sync + 'static,
        H: Fn(Order<I>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Done, ApiError>> + Send + 'static,
    {
        self.add(action, names_of::<I>(), erase::<I, H, Fut>(handler), false)
    }

    /// Like [`Self::register`], for the few actions a program never sees, not even to ask for
    /// them: those that are the consent of a person, or answer with a secret.
    pub fn register_for_people<I, H, Fut>(
        &mut self,
        action: Action,
        handler: H,
    ) -> Result<(), CatalogueError>
    where
        I: DeserializeOwned + Send + Sync + 'static,
        H: Fn(Order<I>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Done, ApiError>> + Send + 'static,
    {
        self.add(action, names_of::<I>(), erase::<I, H, Fut>(handler), true)
    }

    fn add(
        &mut self,
        action: Action,
        fields: Option<&[&'static str]>,
        prepare: Prepare,
        is_for_people: bool,
    ) -> Result<(), CatalogueError> {
        self.check(&action, fields, &prepare)
            .map_err(|fault| CatalogueError {
                action: action.name,
                fault,
            })?;
        let entry = Registered {
            action,
            prepare,
            is_for_people,
        };
        self.entries.insert(action.name, entry);
        Ok(())
    }

    fn check(
        &self,
        action: &Action,
        fields: Option<&[&'static str]>,
        prepare: &Prepare,
    ) -> Result<(), Fault> {
        if !is_code(action.name) {
            return Err(Fault::BadName);
        }
        if self.entries.contains_key(action.name) {
            return Err(Fault::Duplicate);
        }
        if action.runs == Runs::Job {
            return Err(Fault::Job);
        }
        let mut fields = fields.ok_or(Fault::NotAStruct)?.to_vec();
        let mut inputs: Vec<&str> = action.inputs.iter().map(|input| input.name).collect();
        fields.sort_unstable();
        inputs.sort_unstable();
        if fields != inputs {
            return Err(Fault::OtherNames {
                inputs: inputs.join(", "),
                fields: fields.join(", "),
            });
        }
        for which in [Example::AllInputs, Example::OnlyNeeded] {
            let example = action.example(which);
            action.check(&example).map_err(Fault::BadLimits)?;
            serde_json::to_value(&example)
                .and_then(|body| prepare(&body).map(drop))
                .map_err(|reason| Fault::DoesNotFit {
                    which,
                    reason: reason.to_string(),
                })?;
        }
        Ok(())
    }

    pub(crate) fn find(&self, name: &str) -> Option<&Registered> {
        self.entries.get(name)
    }

    /// Every action, by name: for the test that compares them with the language files.
    pub fn all(&self) -> impl Iterator<Item = &Action> {
        self.entries.values().map(|entry| &entry.action)
    }

    /// What this caller may do at one place at least, with what they hold; a program may only
    /// ask for some of it. An action that would be refused everywhere is not in it.
    pub fn list(&self, caller: &Caller, held: &[Held]) -> Vec<&Action> {
        self.entries
            .values()
            .filter(|entry| !(entry.is_for_people && caller.is_program()))
            .map(|entry| &entry.action)
            .filter(|action| may_somewhere(held, action))
            .collect()
    }
}

fn may_somewhere(held: &[Held], action: &Action) -> bool {
    if action.target == Target::None {
        return may(held, action.right, &[]);
    }
    held.iter().any(|one| {
        let line = match &one.scope {
            Scope::Installation => Vec::new(),
            Scope::Site(site) => vec![site.clone()],
        };
        may(held, action.right, &line)
    })
}

/// A mistake in the program: an action that cannot be in the catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueError {
    pub action: &'static str,
    pub fault: Fault,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    BadName,
    Duplicate,
    /// Work that takes time cannot be run yet.
    Job,
    NotAStruct,
    /// The inputs of the constant and the fields of the handler's type.
    OtherNames {
        inputs: String,
        fields: String,
    },
    /// Not even the example made from the constant passes its own check.
    BadLimits(InputError),
    DoesNotFit {
        which: Example,
        reason: String,
    },
}

impl fmt::Display for CatalogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The action {:?} cannot be added: ", self.action)?;
        match &self.fault {
            Fault::BadName => f.write_str(
                "its name must be words of lower-case letters, digits and underscores, joined by \
                 dots, such as server.accept.",
            ),
            Fault::Duplicate => f.write_str("there is one with this name already."),
            Fault::Job => f.write_str("it runs as a job, and jobs do not exist yet."),
            Fault::NotAStruct => f.write_str(
                "its handler must read the inputs into a plain struct with named fields.",
            ),
            Fault::OtherNames { inputs, fields } => write!(
                f,
                "it describes the inputs [{inputs}], but its handler reads [{fields}]."
            ),
            Fault::BadLimits(broken) => write!(
                f,
                "the limits of its inputs contradict each other. An example made from them was \
                 refused: {broken}"
            ),
            Fault::DoesNotFit { which, reason } => {
                let which = match which {
                    Example::AllInputs => "all inputs",
                    Example::OnlyNeeded => "only the needed inputs",
                };
                write!(
                    f,
                    "its handler cannot read an example with {which}: {reason}."
                )
            }
        }
    }
}

impl std::error::Error for CatalogueError {}

#[cfg(test)]
mod tests;
