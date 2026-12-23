//! A tool for each action, made from the one description of it.

use bh_model::action::{Action, Effect, Input, Kind, MAX_TARGETS, Target, Type};
use serde_json::{Map, Value as Json, json};

/// How many tools one answer lists.
const PAGE: usize = 100;

/// `server.accept` is the tool `server_accept`: not every client takes a dot.
pub(crate) fn name_of(action: &Action) -> String {
    action.name.replace('.', "_")
}

/// One page of the tools, which are in the order of their names and so by kind.
pub(crate) fn list(actions: &[Action], after: Option<&str>) -> Json {
    let mut named: Vec<(String, &Action)> = actions.iter().map(|one| (name_of(one), one)).collect();
    named.sort_by(|(one, _), (other, _)| one.cmp(other));
    named.retain(|(name, _)| after.is_none_or(|after| name.as_str() > after));
    let has_more = named.len() > PAGE;
    named.truncate(PAGE);
    let tools: Vec<Json> = named.iter().map(|(name, one)| tool(name, one)).collect();
    let mut page = json!({ "tools": tools });
    if let (true, Some((last, _))) = (has_more, named.last()) {
        page["nextCursor"] = json!(last);
    }
    page
}

fn tool(name: &str, action: &Action) -> Json {
    let is_reading = action.effect == Effect::Reads;
    let mut description = action.sentence.to_owned();
    if !is_reading {
        description.push_str(
            " It does not happen at once: it is tried without changing anything, and then waits \
             as a plan until a person confirms it in the page. The tool plan_show says how it \
             ended.",
        );
    }
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema(action),
        "annotations": {
            "readOnlyHint": is_reading,
            "destructiveHint": action.effect == Effect::Loses,
        },
    })
}

/// The body of `POST /api/do/{name}`, as JSON Schema.
fn schema(action: &Action) -> Json {
    let mut fields = Map::new();
    let mut needed = Vec::new();
    match action.target {
        Target::None => {}
        Target::One(kind) => {
            fields.insert("targets".to_owned(), targets(kind, 1));
            needed.push("targets");
        }
        Target::Many(kind) => {
            fields.insert("targets".to_owned(), targets(kind, MAX_TARGETS));
            needed.push("targets");
        }
    }
    if !action.inputs.is_empty() {
        let inputs = action.inputs.iter();
        let each: Map<String, Json> = inputs
            .clone()
            .map(|input| (input.name.to_owned(), described(input)))
            .collect();
        let must: Vec<&str> = inputs
            .filter(|one| one.needed)
            .map(|one| one.name)
            .collect();
        if !must.is_empty() {
            needed.push("with");
        }
        let with = json!({
            "type": "object",
            "description": "The inputs.",
            "properties": each,
            "required": must,
            "additionalProperties": false,
        });
        fields.insert("with".to_owned(), with);
    }
    json!({
        "type": "object",
        "properties": fields,
        "required": needed,
        "additionalProperties": false,
    })
}

fn targets(kind: Kind, most: usize) -> Json {
    let kind = kind.as_str();
    let ids = json!({
        "type": "array",
        "items": { "type": "string", "format": "uuid" },
        "minItems": 1,
        "maxItems": most,
    });
    if most == 1 {
        return json!({
            "type": "object",
            "description": format!("The {kind} it is done to, by its id."),
            "properties": { "ids": ids },
            "required": ["ids"],
            "additionalProperties": false,
        });
    }
    json!({
        "type": "object",
        "description": format!(
            "What it is done to: either ids, with the id of each {kind}, or where, with a \
             condition. Never both."
        ),
        "properties": {
            "ids": ids,
            "where": {
                "type": "object",
                "description": format!("Each {kind} at a site."),
                "properties": { "site": { "type": "string", "format": "uuid" } },
                "additionalProperties": false,
            },
        },
        "minProperties": 1,
        "maxProperties": 1,
        "additionalProperties": false,
    })
}

fn described(input: &Input) -> Json {
    let mut schema = of(&input.takes);
    let mut description = input.sentence.to_owned();
    if let Type::Whole {
        least, step, unit, ..
    } = input.takes
    {
        if step > 1 {
            description.push_str(&format!(" In steps of {step} from {least}."));
        }
        description.push_str(&measured_in(unit));
    }
    if let Type::Decimal { unit, .. } = input.takes {
        description.push_str(&measured_in(unit));
    }
    schema["description"] = json!(description);
    schema
}

fn measured_in(unit: &str) -> String {
    if unit.is_empty() {
        String::new()
    } else {
        format!(" In {unit}.")
    }
}

fn of(takes: &Type) -> Json {
    match takes {
        Type::Text { longest } | Type::Secret { longest } => {
            json!({ "type": "string", "maxLength": longest })
        }
        Type::Whole { least, most, .. } => {
            json!({ "type": "integer", "minimum": least, "maximum": most })
        }
        Type::Decimal { least, most, .. } => {
            json!({ "type": "number", "minimum": least, "maximum": most })
        }
        Type::Choice(choices) => json!({ "type": "string", "enum": choices }),
        Type::YesNo => json!({ "type": "boolean" }),
        // Such as 192.0.2.10:8443, which no format of JSON Schema names.
        Type::Address => json!({ "type": "string" }),
        Type::Id(_) => json!({ "type": "string", "format": "uuid" }),
        Type::List { of: item, most } => {
            json!({ "type": "array", "items": of(item), "maxItems": most })
        }
    }
}

#[cfg(test)]
mod tests {
    use bh_model::access::Right;
    use bh_model::action::{Gives, Runs};

    use super::*;

    const SET: Action = Action {
        name: "stream.set",
        sentence: "Changes a stream.",
        inputs: &[
            Input::needed("codec", Type::Choice(&["h264", "h265"]), "The codec."),
            Input::optional(
                "rate",
                Type::Whole {
                    least: 1,
                    most: 120,
                    step: 1,
                    unit: "fps",
                },
                "Pictures a second.",
            ),
        ],
        gives: Gives::Nothing,
        right: Right::Configure,
        target: Target::Many(Kind::Stream),
        effect: Effect::Changes,
        runs: Runs::AtOnce,
    };

    const SHOW: Action = Action {
        name: "system.show",
        sentence: "Shows the system.",
        inputs: &[],
        gives: Gives::Value,
        right: Right::See,
        target: Target::None,
        effect: Effect::Reads,
        runs: Runs::AtOnce,
    };

    #[test]
    fn a_tool_says_what_its_action_says() {
        let page = list(&[SHOW, SET], None);
        assert!(page.get("nextCursor").is_none());
        let [set, show] = page["tools"].as_array().unwrap().as_slice() else {
            panic!("two actions are two tools");
        };
        assert_eq!(set["name"], "stream_set");
        assert_eq!(set["annotations"]["readOnlyHint"], false);
        assert!(set["description"].as_str().unwrap().contains("plan_show"));
        let schema = &set["inputSchema"];
        assert_eq!(schema["required"], json!(["targets", "with"]));
        let with = &schema["properties"]["with"];
        assert_eq!(with["required"], json!(["codec"]));
        assert_eq!(with["properties"]["codec"]["enum"], json!(["h264", "h265"]));
        let rate = json!({
            "type": "integer", "minimum": 1, "maximum": 120,
            "description": "Pictures a second. In fps."
        });
        assert_eq!(with["properties"]["rate"], rate);

        assert_eq!(show["annotations"]["readOnlyHint"], true);
        assert_eq!(show["description"], SHOW.sentence);
        let nothing = json!({ "type": "object", "properties": {}, "required": [],
            "additionalProperties": false });
        assert_eq!(show["inputSchema"], nothing);
    }

    #[test]
    fn many_tools_come_in_pages() {
        let names: Vec<&'static str> = (0..=PAGE)
            .map(|number| &*Box::leak(format!("test.n{number:03}").into_boxed_str()))
            .collect();
        let all: Vec<Action> = names
            .into_iter()
            .map(|name| Action { name, ..SHOW })
            .collect();
        let first = list(&all, None);
        assert_eq!(first["tools"].as_array().unwrap().len(), PAGE);
        let after = first["nextCursor"].as_str().unwrap();
        let second = list(&all, Some(after));
        assert_eq!(second["tools"].as_array().unwrap().len(), 1);
        assert!(second.get("nextCursor").is_none());
    }
}
