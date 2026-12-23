//! Running an action, in the same steps for every caller (`docs\architecture\ways.md` 4).

use std::collections::BTreeSet;
use std::sync::Arc;

use bh_model::access::{Held, Right, may};
use bh_model::action::{Action, Call, InputError, MAX_TARGETS, Target, Targets};
use bh_model::error::ApiError;
use bh_model::id::Kind;

use crate::answer::{Answer, Given, Outcome, Refusal, State};
use crate::handler::{Ready, Step};
use crate::host::{Ended, Entry, Host, Wish};
use crate::secrets::Secrets;
use crate::{Caller, Catalogue};

/// One target, and whether the caller may do this to it.
struct Aim {
    target: Option<(Kind, String)>,
    allowed: Result<(), ApiError>,
}

impl Catalogue {
    /// Runs the action `name`, once for each target, one after the other. A target that fails
    /// stops and undoes no other. With `trial` the handlers change nothing.
    ///
    /// What a program wants to change is only tried, whatever it asked for, and then kept as a
    /// plan ([`Host::keep`]). The answer names the plan.
    ///
    /// Dropping the future stops between two steps of a handler, perhaps before its audit entry
    /// is written. So the service runs it in a task that outlives the request.
    pub async fn run(
        &self,
        host: &dyn Host,
        caller: Caller,
        name: &str,
        call: Call,
        trial: bool,
    ) -> Result<Answer, Refusal> {
        // 1. The action and its inputs.
        let entry = self
            .find(name)
            .ok_or_else(|| Refusal::NotFound(no_such_action(name)))?;
        let action = &entry.action;
        if entry.is_for_people && caller.is_program() {
            return Err(Refusal::NeedsConsent(for_people(action)));
        }
        action.check(&call.with)?;
        action.check_targets(call.targets.as_ref())?;
        let secrets = Secrets::of(action, &call.with);
        let handler = serde_json::to_value(&call.with)
            .and_then(|with| (entry.prepare)(&with))
            .map_err(|reason| Refusal::Invalid(unreadable(&reason, &secrets)))?;

        // 2. The targets, and the right at each one.
        let held = host.held(&caller).await.map_err(Refusal::Service)?;
        let aims = aims(host, action, &held, call.targets).await?;

        // 3. What a program may not do by itself is only tried.
        let is_wish = caller.needs_consent(action) && !trial;
        let trial = trial || is_wish;

        // 4. Every row belongs to this site, as long as there are no others.

        // 5. The handler and the audit entry, target by target.
        let caller = Arc::new(caller);
        let mut results = Vec::with_capacity(aims.len());
        for aim in aims {
            results.push(one(host, action, &handler, &caller, &secrets, aim, trial).await);
        }

        // 6. The wish of a program waits for a person, with the targets at which it can succeed.
        let mut plan = None;
        if is_wish {
            let good: Vec<Outcome> = results
                .iter()
                .filter(|one| matches!(one.state, State::Done(_)))
                .cloned()
                .collect();
            if !good.is_empty() {
                let wish = Wish {
                    caller: &caller,
                    action,
                    kind: match action.target {
                        Target::None => None,
                        Target::One(kind) | Target::Many(kind) => Some(kind),
                    },
                    with: &call.with,
                    shown: secrets.hide(serde_json::to_value(&call.with).unwrap_or_default()),
                    results: &good,
                };
                plan = Some(host.keep(wish).await.map_err(Refusal::Service)?);
            }
        }
        Ok(Answer { results, plan })
    }
}

async fn one(
    host: &dyn Host,
    action: &Action,
    handler: &Ready,
    caller: &Arc<Caller>,
    secrets: &Secrets,
    aim: Aim,
    trial: bool,
) -> Outcome {
    let target = aim.target.as_ref().map(|(_, id)| id.clone());
    let ended = match aim.allowed {
        Ok(()) => {
            handler(Step {
                caller: Arc::clone(caller),
                target: target.clone(),
                trial,
            })
            .await
        }
        Err(error) => Err(error),
    };
    let ended = match ended {
        Ok(mut done) => {
            done.before = secrets.hide(done.before);
            done.after = secrets.hide(done.after);
            Ok(done)
        }
        Err(error) => Err(secrets.hide_in_error(error)),
    };
    let (said, before, after) = match &ended {
        Ok(done) => (Ended::Done, done.before.clone(), done.after.clone()),
        Err(error) => {
            let code = error.code.clone();
            (
                Ended::Failed { code },
                Default::default(),
                Default::default(),
            )
        }
    };
    host.record(Entry {
        caller,
        action: action.name,
        effect: action.effect,
        target: aim.target.as_ref().map(|(kind, id)| (*kind, id.as_str())),
        trial,
        ended: said,
        before,
        after,
    })
    .await;
    let state = match ended {
        Ok(done) => State::Done(Given::new(action.gives, done, trial)),
        Err(error) => State::Failed { error },
    };
    Outcome { target, state }
}

async fn aims(
    host: &dyn Host,
    action: &Action,
    held: &[Held],
    targets: Option<Targets>,
) -> Result<Vec<Aim>, Refusal> {
    let kind = match action.target {
        Target::None => {
            // It lies at no site, so only a grant on the whole installation reaches it.
            return Ok(vec![Aim {
                target: None,
                allowed: allowed(may(held, action.right, &[]), action),
            }]);
        }
        Target::One(kind) | Target::Many(kind) => kind,
    };
    let (ids, is_selection) = match targets {
        None => return Err(InputError::TargetsMissing { kind }.into()),
        Some(Targets::Ids(ids)) => (ids, false),
        Some(Targets::Where(selection)) => {
            let found = host.select(kind, &selection).await;
            match found.map_err(Refusal::Service)? {
                Some(ids) => (ids, true),
                None => return Err(Refusal::Invalid(no_selection(kind))),
            }
        }
    };
    if ids.len() > MAX_TARGETS {
        return Err(InputError::TooManyTargets { most: MAX_TARGETS }.into());
    }
    let ids = each_once(ids);
    let lines = host.lines(kind, &ids).await.map_err(Refusal::Service)?;
    let mut aims = Vec::with_capacity(ids.len());
    for id in ids {
        // What a user may not see does not exist for them.
        let seen = lines.get(&id).filter(|line| may(held, Right::See, line));
        let allowed = match seen {
            None if is_selection => continue,
            None => Err(no_such_target(kind, &id)),
            Some(line) => allowed(may(held, action.right, line), action),
        };
        aims.push(Aim {
            target: Some((kind, id)),
            allowed,
        });
    }
    Ok(aims)
}

/// In lower case, in the order they came in.
fn each_once(ids: Vec<String>) -> Vec<String> {
    let mut known = BTreeSet::new();
    ids.into_iter()
        .map(|id| id.to_ascii_lowercase())
        .filter(|id| known.insert(id.clone()))
        .collect()
}

fn allowed(may: bool, action: &Action) -> Result<(), ApiError> {
    if may {
        return Ok(());
    }
    // As the page and the grants write it.
    let right = serde_json::to_value(action.right).unwrap_or_default();
    let right = right.as_str().unwrap_or_default();
    let sentence = format!(
        "You may not do this here, because none of your groups has the right {right:?} at this \
         place: ask an administrator for it."
    );
    Err(ApiError::new("action.not_allowed", sentence)
        .with("action", action.name)
        .with("right", right))
}

fn no_such_action(name: &str) -> ApiError {
    let shown: String = name.chars().take(100).collect();
    let sentence = format!(
        "There is no action {shown:?} in this version: load the page again, or ask for the list \
         of actions."
    );
    ApiError::new("action.not_found", sentence).with("action", shown)
}

fn no_such_target(kind: Kind, id: &str) -> ApiError {
    let kind = kind.as_str();
    let sentence = format!(
        "There is no {kind} with the id {id}, or you may not see it: load the list again and \
         choose anew."
    );
    ApiError::new("targets.not_found", sentence)
        .with("kind", kind)
        .with("id", id)
}

fn no_selection(kind: Kind) -> ApiError {
    let kind = kind.as_str();
    let sentence = format!(
        "Choosing each {kind} by a condition is not supported yet: name them by their ids."
    );
    ApiError::new("targets.selection_unsupported", sentence).with("kind", kind)
}

fn for_people(action: &Action) -> ApiError {
    let sentence = format!(
        "Nothing was done, because {:?} is for a person only and never for a program: do it in \
         the page yourself.",
        action.name
    );
    ApiError::new("action.for_people_only", sentence).with("action", action.name)
}

/// The inputs passed the constant but not the finer rules of the handler's type. The reason
/// repeats the refused value, so it is left out when that may be a secret.
fn unreadable(reason: &serde_json::Error, secrets: &Secrets) -> ApiError {
    let reason = if secrets.is_empty() {
        reason.to_string()
    } else {
        "one of them breaks a rule of its own".to_owned()
    };
    let sentence = format!("The inputs cannot be used: {reason}. Correct them and try again.");
    ApiError::new("action.inputs_invalid", sentence).with("reason", reason)
}

#[cfg(test)]
mod tests;
