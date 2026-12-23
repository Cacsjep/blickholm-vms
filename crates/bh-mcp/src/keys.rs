//! Access keys. A key is random and long, so its SHA-256 is stored: a slow hash, as for a
//! password, would make every call of a program cost half a second and protect nothing more.

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_db::DbError;
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::error::ApiError;
use bh_model::id::KeyId;
use bh_model::key::{AccessKey, MAX_KEYS};
use bh_model::name::DisplayName;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::{Database, query_error};

/// So that a person, and a program that looks for leaked secrets, knows what it is.
const PREFIX: &str = "bhk_";
const HEX_DIGITS: usize = 64;

pub const LIST: Action = Action {
    name: "key.list",
    sentence: "Lists the access keys of all users, without the keys themselves.",
    inputs: &[],
    gives: Gives::List(Kind::Key),
    right: Right::ManageAccess,
    target: Target::None,
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const ADD: Action = Action {
    name: "key.add",
    sentence: "Makes an access key with which a program reads what the signed-in user may see, and \
               asks for changes. It is shown this one time.",
    inputs: &[
        Input::needed(
            "name",
            Type::Text { longest: 64 },
            "What the key is for. The audit log names it.",
        ),
        Input::needed(
            "days",
            Type::Whole {
                least: 1,
                most: 365,
                step: 1,
                unit: "",
            },
            "After how many days it ends.",
        ),
    ],
    gives: Gives::Value,
    right: Right::ManageAccess,
    target: Target::None,
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const END: Action = Action {
    name: "key.end",
    sentence: "Ends an access key, so that no program gets in with it any more, and refuses its \
               plans that still wait.",
    inputs: &[],
    gives: Gives::Nothing,
    right: Right::ManageAccess,
    target: Target::Many(Kind::Key),
    effect: Effect::Loses,
    runs: Runs::AtOnce,
};

#[derive(Deserialize)]
struct Add {
    name: DisplayName,
    days: u16,
}

pub(crate) fn register(
    database: &Database,
    catalogue: &mut Catalogue,
) -> Result<(), CatalogueError> {
    let db = database.clone();
    catalogue.register(LIST, move |_: Order<NoInputs>| list(db.clone()))?;
    let db = database.clone();
    // Its answer is a secret, which must not reach a program or the results of a plan.
    catalogue.register_for_people(ADD, move |order: Order<Add>| add(db.clone(), order))?;
    let db = database.clone();
    catalogue.register(END, move |order: Order<NoInputs>| end(db.clone(), order))
}

/// What is stored of a key; nothing for a text that cannot be one.
pub(crate) fn hash_of(key: &str) -> Option<String> {
    let digits = key.strip_prefix(PREFIX)?;
    let is_key = digits.len() == HEX_DIGITS && digits.bytes().all(|c| c.is_ascii_hexdigit());
    is_key.then(|| bh_auth::token_hash(key))
}

async fn list(database: Database) -> Result<Done, ApiError> {
    let keys = database()?.access_keys().await;
    Done::giving(&keys.map_err(|why| query_error(&why))?)
}

async fn add(database: Database, order: Order<Add>) -> Result<Done, ApiError> {
    let db = database()?;
    let Add { name, days } = &*order.inputs;
    let user = &order.caller.user;
    let keys = db.access_keys().await.map_err(|why| query_error(&why))?;
    let mut own = keys.iter().filter(|key| key.user.id == user.id);
    if own.clone().count() >= MAX_KEYS {
        return Err(too_many());
    }
    let lower = name.as_str().to_lowercase();
    if own.any(|key| key.name.as_str().to_lowercase() == lower) {
        return Err(name_taken(name));
    }
    if order.trial {
        let after = json!({ "name": name, "days": days });
        return Ok(Done::nothing().changed(Json::Null, after));
    }
    let token = bh_auth::new_token().map_err(|why| why.api_error())?;
    let secret = format!("{PREFIX}{token}");
    let hash = bh_auth::token_hash(&secret);
    let id = match db.add_access_key(&user.id, name, &hash, *days).await {
        Ok(Some(id)) => id,
        Ok(None) => return Err(too_many()),
        // Somebody was faster.
        Err(DbError::Duplicate { .. }) => return Err(name_taken(name)),
        Err(why) => return Err(query_error(&why)),
    };
    let key = stored(&database, &id).await?;
    let shown = json!(key);
    // The audit log gets the key without its secret.
    Ok(Done::giving(&json!({ "key": key, "secret": secret }))?.changed(Json::Null, shown))
}

async fn end(database: Database, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let id: KeyId = order.id()?;
    let key = stored(&database, &id).await?;
    if !order.trial {
        let by = &order.caller.user.name;
        let ended = database()?.end_access_key(&id, by).await;
        if !ended.map_err(|why| query_error(&why))? {
            return Err(not_found(&id));
        }
    }
    Ok(Done::nothing().changed(json!(key), Json::Null))
}

async fn stored(database: &Database, id: &KeyId) -> Result<AccessKey, ApiError> {
    let key = database()?.access_key(id).await;
    let key = key.map_err(|why| query_error(&why))?;
    key.ok_or_else(|| not_found(id))
}

fn not_found(id: &KeyId) -> ApiError {
    let id = id.as_str();
    let sentence = format!(
        "There is no access key with the id {id}, perhaps because it was ended in the meantime: \
         load the list again."
    );
    ApiError::new("key.not_found", sentence).with("id", id)
}

fn name_taken(name: &DisplayName) -> ApiError {
    let name = name.as_str();
    let sentence = format!(
        "No key was made, because you have a key called {name:?} already, and the audit log tells \
         keys apart by their names: choose another name, or end the other key first."
    );
    ApiError::new("key.name_taken", sentence).with("name", name)
}

fn too_many() -> ApiError {
    let sentence = format!(
        "No key was made, because you have {MAX_KEYS} already: end one that is no longer needed."
    );
    ApiError::new("key.too_many", sentence).with("most", MAX_KEYS.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_text_in_the_form_of_a_key_is_looked_up() {
        let key = format!("{PREFIX}{}", bh_auth::new_token().unwrap());
        assert_eq!(hash_of(&key), Some(bh_auth::token_hash(&key)));
        let digits = key.trim_start_matches(PREFIX);
        let bad = [
            "",
            PREFIX,
            digits,
            &key[..key.len() - 1],
            &format!("{key}0"),
            &format!("{PREFIX}{}", "x".repeat(HEX_DIGITS)),
        ];
        for text in bad {
            assert_eq!(hash_of(text), None, "{text}");
        }
    }
}
