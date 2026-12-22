use std::collections::BTreeSet;

use serde::Deserialize;

use super::*;
use crate::error::is_code;
use crate::id::SiteId;

const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

const ACCEPT: Action = Action {
    name: "server.accept",
    sentence: "Accepts a server that asked to join, so that it belongs to the system.",
    inputs: &[Input::needed(
        "site",
        Type::Id(Kind::Site),
        "The site it belongs to.",
    )],
    gives: Gives::Thing(Kind::Server),
    right: Right::Operate,
    target: Target::Many(Kind::Server),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

/// One input of every type.
const EVERYTHING: Action = Action {
    name: "test.everything",
    sentence: "Takes one input of every type.",
    inputs: &[
        Input::needed("text", Type::Text { longest: 5 }, "A text."),
        Input::optional("secret", Type::Secret { longest: 5 }, "A secret."),
        Input::optional(
            "whole",
            Type::Whole {
                least: 10,
                most: 60,
                step: 5,
                unit: "s",
            },
            "A whole number.",
        ),
        Input::optional(
            "decimal",
            Type::Decimal {
                least: 0.5,
                most: 2.0,
                step: 0.1,
                unit: "",
            },
            "A number.",
        ),
        Input::optional("choice", Type::Choice(&["low", "high"]), "A choice."),
        Input::optional("yes_no", Type::YesNo, "Yes or no."),
        Input::optional("address", Type::Address, "An address."),
        Input::optional("id", Type::Id(Kind::Server), "An id."),
        Input::optional(
            "list",
            Type::List {
                of: &Type::Choice(&["a", "b"]),
                most: 2,
            },
            "A list.",
        ),
    ],
    gives: Gives::Nothing,
    right: Right::See,
    target: Target::None,
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

fn inputs(json: &str) -> Inputs {
    serde_json::from_str(json).unwrap()
}

/// `EVERYTHING` with its needed input and this one.
fn code_of(name: &str, value: &str) -> Option<&'static str> {
    let with = inputs(&format!(r#"{{"text":"a","{name}":{value}}}"#));
    EVERYTHING.check(&with).err().map(|error| error.code())
}

#[test]
fn values_inside_the_limits_are_taken() {
    let good = [
        ("text", r#""éééé\n""#),
        ("secret", r#""12345""#),
        ("whole", "10"),
        ("whole", "60"),
        ("decimal", "0.5"),
        ("decimal", "2"),
        ("choice", r#""high""#),
        ("yes_no", "false"),
        ("address", r#""192.0.2.10:8443""#),
        ("id", &format!("\"{ID}\"")),
        ("list", "[]"),
        ("list", r#"["a","b"]"#),
    ];
    for (name, value) in good {
        // The text itself is given twice here, and the later one counts.
        assert_eq!(code_of(name, value), None, "{name} {value}");
    }
}

#[test]
fn values_outside_the_limits_are_refused() {
    let bad = [
        ("text", r#""123456""#, "input.too_long"),
        ("text", r#""a\u0000""#, "input.control_character"),
        ("text", r#""""#, "input.missing"),
        ("text", "null", "input.wrong_type"),
        ("secret", r#""123456""#, "input.too_long"),
        ("whole", "9", "input.out_of_range"),
        ("whole", "61", "input.out_of_range"),
        ("whole", "12", "input.off_step"),
        ("whole", "15.0", "input.wrong_type"),
        ("whole", "99999999999999999999", "input.wrong_type"),
        ("whole", r#""15""#, "input.wrong_type"),
        ("decimal", "0.4", "input.out_of_range"),
        ("decimal", "3", "input.out_of_range"),
        ("choice", r#""Low""#, "input.not_a_choice"),
        ("choice", "1", "input.wrong_type"),
        ("yes_no", r#""true""#, "input.wrong_type"),
        ("address", r#""192.0.2.10""#, "input.address_invalid"),
        ("id", r#""7""#, "input.id_invalid"),
        ("list", r#"["a","b","a"]"#, "input.too_many"),
        ("list", r#"["c"]"#, "input.not_a_choice"),
        ("list", r#"{"a":1}"#, "input.wrong_type"),
        ("other", "1", "input.unknown"),
    ];
    for (name, value, code) in bad {
        assert_eq!(code_of(name, value), Some(code), "{name} {value}");
    }
}

#[test]
fn a_step_is_counted_over_the_whole_range() {
    let takes = Type::Whole {
        least: i64::MIN,
        most: i64::MAX,
        step: 2,
        unit: "",
    };
    let inputs = [Input::needed("n", takes, "A number.")];
    let action = Action {
        inputs: Box::leak(Box::new(inputs)),
        ..EVERYTHING
    };
    let checked = |number: i64| {
        let with = Inputs::from([("n".to_owned(), Value::Whole(number))]);
        action.check(&with)
    };
    assert_eq!(checked(i64::MAX - 1), Ok(()));
    assert!(checked(i64::MAX).is_err());
}

#[test]
fn what_is_needed_and_what_is_not_described() {
    assert_eq!(
        ACCEPT.check(&Inputs::new()),
        Err(InputError::Missing { input: "site" })
    );
    let with = inputs(&format!(r#"{{"site":"{ID}","sight":1}}"#));
    assert_eq!(
        ACCEPT.check(&with),
        Err(InputError::Unknown {
            input: "sight".to_owned(),
            known: "site".to_owned()
        })
    );
    assert_eq!(
        ACCEPT.check(&inputs(&format!(r#"{{"site":"{ID}"}}"#))),
        Ok(())
    );
}

#[test]
fn a_secret_is_never_repeated() {
    let with = inputs(r#"{"text":"a","secret":"only-for-this-test"}"#);
    let answer = EVERYTHING.check(&with).unwrap_err().api_error();
    let json = serde_json::to_string(&answer).unwrap();
    assert!(!json.contains("only-for"), "{json}");
}

#[test]
fn the_examples_pass_the_check_and_fit_a_handler() {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Accept {
        site: SiteId,
    }

    for action in [ACCEPT, EVERYTHING] {
        for which in [Example::AllInputs, Example::OnlyNeeded] {
            let example = action.example(which);
            assert_eq!(action.check(&example), Ok(()), "{} {which:?}", action.name);
        }
    }
    let all = EVERYTHING.example(Example::AllInputs);
    assert_eq!(all.len(), EVERYTHING.inputs.len());
    let needed = EVERYTHING.example(Example::OnlyNeeded);
    assert_eq!(needed.keys().collect::<Vec<_>>(), ["text"]);

    let json = serde_json::to_value(ACCEPT.example(Example::AllInputs)).unwrap();
    let read = serde_json::from_value::<Accept>(json).unwrap();
    assert_eq!(read.site.as_str(), "00000000-0000-4000-8000-000000000000");
}

#[test]
fn a_call_is_read_and_its_targets_are_checked() {
    let one = Action {
        target: Target::One(Kind::Server),
        ..ACCEPT
    };
    let ids = |list: &str| format!(r#"{{"targets":{{"ids":[{list}]}}}}"#);
    let two = ids(&format!(r#""{ID}","{ID}""#));
    let single = ids(&format!("\"{ID}\""));
    let site = format!(r#"{{"targets":{{"where":{{"site":"{ID}"}}}},"with":{{}}}}"#);
    let every = r#"{"targets":{"where":{}}}"#.to_owned();
    let cases = [
        (EVERYTHING, "{}".to_owned(), None),
        (EVERYTHING, single.clone(), Some("targets.not_taken")),
        (ACCEPT, "{}".to_owned(), Some("targets.missing")),
        (ACCEPT, ids(""), Some("targets.missing")),
        (ACCEPT, every, Some("targets.missing")),
        (ACCEPT, ids("\"7\""), Some("targets.id_invalid")),
        (ACCEPT, single.clone(), None),
        (ACCEPT, two.clone(), None),
        (ACCEPT, site.clone(), None),
        (one, single, None),
        (one, two, Some("targets.not_one")),
        (one, site, Some("targets.not_one")),
    ];
    for (action, json, code) in cases {
        let call = serde_json::from_str::<Call>(&json).unwrap();
        let checked = action.check_targets(call.targets.as_ref());
        assert_eq!(checked.err().map(|error| error.code()), code, "{json}");
    }
    let many = Targets::Ids(vec![ID.to_owned(); MAX_TARGETS + 1]);
    let error = ACCEPT.check_targets(Some(&many)).unwrap_err();
    assert_eq!(error.code(), "targets.too_many");
}

#[test]
fn a_call_is_only_a_try_when_it_says_so() {
    for (json, tries) in [
        ("{}", false),
        (r#"{"try":false}"#, false),
        (r#"{"try":true}"#, true),
    ] {
        let call = serde_json::from_str::<Call>(json).unwrap();
        assert_eq!(call.try_first, tries, "{json}");
    }
}

#[test]
fn a_call_with_an_unknown_field_is_not_read() {
    for json in [
        r#"{"tried":true}"#,
        r#"{"try":"yes"}"#,
        r#"{"targets":{"where":{"folder":"x"}}}"#,
        r#"{"targets":{"all":true}}"#,
        r#"{"with":[]}"#,
    ] {
        assert!(serde_json::from_str::<Call>(json).is_err(), "{json}");
    }
}

#[test]
fn a_value_goes_through_json_unchanged() {
    let json = r#"{"a":null,"b":true,"c":-7,"d":0.5,"e":"x","f":[1,{"g":[]}]}"#;
    let read = inputs(json);
    assert_eq!(serde_json::to_string(&read).unwrap(), json);
}

#[test]
fn an_action_is_written_for_the_page() {
    let json = serde_json::to_string(&ACCEPT).unwrap();
    assert_eq!(
        json,
        concat!(
            r#"{"name":"server.accept","#,
            r#""sentence":"Accepts a server that asked to join, so that it belongs to the system.","#,
            r#""inputs":[{"name":"site","takes":{"type":"id","limits":"site"},"needed":true,"#,
            r#""sentence":"The site it belongs to."}],"#,
            r#""gives":{"gives":"thing","kind":"server"},"right":"operate","#,
            r#""target":{"count":"many","kind":"server"},"effect":"changes","runs":"at_once"}"#
        )
    );
    assert!(serde_json::to_string(&EVERYTHING).is_ok());
}

#[test]
fn every_error_is_a_plain_sentence_with_a_code_of_its_own() {
    let (input, text) = ("rate", || "x".to_owned());
    let kind = Kind::Server;
    let all = [
        InputError::Unknown {
            input: text(),
            known: text(),
        },
        InputError::Missing { input },
        InputError::WrongType {
            input,
            wanted: "a text",
        },
        InputError::TooLong { input, most: 5 },
        InputError::ControlCharacter { input },
        InputError::OutOfRange {
            input,
            given: text(),
            least: text(),
            most: text(),
        },
        InputError::OffStep {
            input,
            given: text(),
            least: text(),
            step: text(),
        },
        InputError::NotAChoice {
            input,
            given: text(),
            choices: text(),
        },
        InputError::BadAddress {
            input,
            said: "\"x\" is not an address: it must be a host and a port.".to_owned(),
        },
        InputError::BadId {
            input,
            kind,
            given: text(),
        },
        InputError::TooManyInList { input, most: 5 },
        InputError::NoTargetsTaken,
        InputError::TargetsMissing { kind },
        InputError::NotOneTarget { kind },
        InputError::TooManyTargets { most: 5 },
        InputError::BadTarget {
            kind,
            given: text(),
        },
    ];
    for error in &all {
        let answer = error.api_error();
        assert!(is_code(&answer.code), "{}", answer.code);
        let text = answer.error;
        assert!(text.ends_with('.') && text.contains(": "), "{text}");
        assert!(!text.contains("  ") && !text.contains('\n'), "{text}");
    }
    let codes: BTreeSet<&str> = all.iter().map(InputError::code).collect();
    assert_eq!(codes.len(), all.len());
    let none = InputError::Unknown {
        input: text(),
        known: String::new(),
    };
    assert!(none.to_string().contains("takes none"));
}
