use bh_model::access::{BuiltInRole, Right};
use bh_model::action::{Effect, Gives, Input, Type};
use bh_model::id::{Kind, SiteId, UserId};
use bh_model::user::User;
use serde::Deserialize;

use super::*;
use crate::{NoInputs, Way};

const SET: Action = Action {
    name: "server.set",
    sentence: "Changes a server.",
    inputs: &[
        Input::needed("name", Type::Text { longest: 20 }, "Its name."),
        Input::optional(
            "days",
            Type::Whole {
                least: 1,
                most: 30,
                step: 1,
                unit: "",
            },
            "Days.",
        ),
    ],
    gives: Gives::Nothing,
    right: Right::Operate,
    target: Target::Many(Kind::Server),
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

#[derive(Deserialize)]
#[allow(dead_code)]
struct Fits {
    name: String,
    days: Option<u8>,
}

async fn done<I>(_: Order<I>) -> Result<Done, ApiError> {
    Ok(Done::nothing())
}

fn fault<I: DeserializeOwned + Send + Sync + 'static>(action: Action) -> Option<Fault> {
    Catalogue::new()
        .register(action, done::<I>)
        .err()
        .map(|error| error.fault)
}

#[test]
fn an_action_that_fits_its_handler_is_taken_once() {
    let mut catalogue = Catalogue::new();
    catalogue.register(SET, done::<Fits>).unwrap();
    catalogue.register(SHOW, done::<NoInputs>).unwrap();
    let error = catalogue.register(SET, done::<Fits>).unwrap_err();
    assert_eq!(error.fault, Fault::Duplicate);
    assert!(error.to_string().contains("server.set"), "{error}");
    let names: Vec<&str> = catalogue.all().map(|action| action.name).collect();
    assert_eq!(names, ["server.set", "system.show"]);
}

#[test]
fn a_bad_name_and_a_job_are_refused() {
    for name in ["", "accept", "Server.accept", "server accept"] {
        assert_eq!(
            fault::<Fits>(Action { name, ..SET }),
            Some(Fault::BadName),
            "{name}"
        );
    }
    let job = Action {
        runs: Runs::Job,
        ..SET
    };
    assert_eq!(fault::<Fits>(job), Some(Fault::Job));
}

#[test]
fn a_type_with_other_names_is_refused() {
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Forgotten {
        name: String,
    }
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Undescribed {
        name: String,
        days: Option<u8>,
        more: Option<u8>,
    }
    let names = |fields: &str| {
        Some(Fault::OtherNames {
            inputs: "days, name".to_owned(),
            fields: fields.to_owned(),
        })
    };
    assert_eq!(fault::<Forgotten>(SET), names("name"));
    assert_eq!(fault::<Undescribed>(SET), names("days, more, name"));
    assert_eq!(fault::<()>(SHOW), Some(Fault::NotAStruct));
}

#[test]
fn a_type_that_cannot_read_an_example_is_refused() {
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct WrongType {
        name: u8,
        days: Option<u8>,
    }
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct AllNeeded {
        name: String,
        days: u8,
    }
    let which = |fault| match fault {
        Some(Fault::DoesNotFit { which, .. }) => Some(which),
        _ => None,
    };
    assert_eq!(which(fault::<WrongType>(SET)), Some(Example::AllInputs));
    assert_eq!(which(fault::<AllNeeded>(SET)), Some(Example::OnlyNeeded));
}

#[test]
fn limits_that_nothing_can_meet_are_refused() {
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Way {
        way: String,
    }
    const NO_CHOICE: &[Input] = &[Input::needed("way", Type::Choice(&[]), "No choice.")];
    let broken = Action {
        inputs: NO_CHOICE,
        ..SET
    };
    assert!(matches!(fault::<Way>(broken), Some(Fault::BadLimits(_))));
}

fn caller(way: Way) -> Caller {
    let id = UserId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap();
    Caller {
        user: User {
            id,
            name: "Jörg".to_owned(),
        },
        way,
        from: "192.0.2.7".to_owned(),
    }
}

#[test]
fn the_list_holds_what_the_caller_may_use() {
    let mut catalogue = Catalogue::new();
    catalogue.register(SET, done::<Fits>).unwrap();
    catalogue.register(SHOW, done::<NoInputs>).unwrap();
    let names = |way: Way, scope: Option<Scope>| -> Vec<&str> {
        let held: Vec<Held> = scope
            .into_iter()
            .map(|scope| Held {
                role: BuiltInRole::Administrator,
                scope,
            })
            .collect();
        let list = catalogue.list(&caller(way), &held);
        list.into_iter().map(|action| action.name).collect()
    };
    let site = SiteId::parse("00000000-0000-4000-8000-000000000001").unwrap();
    let everywhere = || Some(Scope::Installation);
    assert_eq!(
        names(Way::Page, everywhere()),
        ["server.set", "system.show"]
    );
    assert_eq!(names(Way::Page, Some(Scope::Site(site))), ["server.set"]);
    assert_eq!(names(Way::Page, None), [""; 0]);
    assert_eq!(
        names(Way::Agent, everywhere()),
        ["server.set", "system.show"],
        "a program may ask for a change"
    );
}

#[test]
fn what_is_for_people_is_not_shown_to_a_program() {
    let mut catalogue = Catalogue::new();
    catalogue.register_for_people(SET, done::<Fits>).unwrap();
    let held = [Held {
        role: BuiltInRole::Administrator,
        scope: Scope::Installation,
    }];
    assert_eq!(catalogue.list(&caller(Way::Page), &held).len(), 1);
    assert!(catalogue.list(&caller(Way::Agent), &held).is_empty());
}

#[test]
fn a_listed_action_says_what_a_form_needs() {
    let json = serde_json::to_value(SET).unwrap();
    assert_eq!(json["name"], "server.set");
    assert_eq!(json["effect"], "changes");
    assert_eq!(json["runs"], "at_once");
    assert_eq!(json["target"]["count"], "many");
    assert_eq!(json["target"]["kind"], "server");
    assert_eq!(json["inputs"][1]["name"], "days");
    assert_eq!(json["inputs"][1]["takes"]["limits"]["most"], 30);
}
