//! What a program may do, and what becomes of its wishes.

use super::*;

fn key() -> Way {
    Way::Mcp {
        id: KeyId::parse(ONE).unwrap(),
        key: "Reports".to_owned(),
    }
}

#[tokio::test]
async fn what_a_program_wants_to_change_is_tried_and_kept() {
    let host = Fake::with(Scope::Installation);
    let (catalogue, ran) = catalogue();
    let answer = catalogue
        .run(&host, caller(key()), "server.set", set(&[ONE, TWO]), false)
        .await
        .unwrap();
    assert_eq!(codes(&answer), ["done", "server.away"]);
    assert_eq!(answer.plan, Some(PlanId::parse(HERE).unwrap()));
    let ran = ran.lock().unwrap().clone();
    assert!(ran.iter().all(|(_, trial)| *trial), "{ran:?}");
    assert!(host.written().iter().all(|entry| entry.trial));
    let expected = Kept {
        targets: vec![Some(ONE.to_owned())],
        password: json!(SECRET),
        shown: json!({"name": "REC", "password": "***"}),
    };
    assert_eq!(*host.kept.lock().unwrap(), [expected]);
}

#[tokio::test]
async fn no_plan_is_made_of_what_cannot_succeed_or_was_only_tried() {
    let host = Fake::with(Scope::Installation);
    let (catalogue, _) = catalogue();
    for (target, trial) in [(TWO, false), (ONE, true)] {
        let answer = catalogue
            .run(&host, caller(key()), "server.set", set(&[target]), trial)
            .await
            .unwrap();
        assert_eq!(answer.plan, None, "{target}");
    }
    assert!(host.kept.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_program_reads_at_once() {
    let host = Fake::with(Scope::Installation);
    let (catalogue, _) = catalogue();
    let answer = catalogue
        .run(&host, caller(key()), "system.show", call(json!({})), false)
        .await
        .unwrap();
    assert_eq!((codes(&answer), &answer.plan), (vec!["done"], &None));
}

#[tokio::test]
async fn a_person_who_confirms_changes_at_once() {
    let host = Fake::with(Scope::Installation);
    let (catalogue, ran) = catalogue();
    let way = Way::Confirmed {
        key: "Reports".to_owned(),
    };
    let answer = catalogue
        .run(&host, caller(way), "server.set", set(&[ONE]), false)
        .await
        .unwrap();
    assert_eq!(answer.plan, None);
    assert_eq!(*ran.lock().unwrap(), [(ONE.to_owned(), false)]);
}

#[tokio::test]
async fn a_program_cannot_even_try_what_is_for_people() {
    async fn never(_: Order<NoInputs>) -> Result<Done, ApiError> {
        panic!("it ran")
    }
    let host = Fake::with(Scope::Installation);
    let mut catalogue = Catalogue::new();
    catalogue.register_for_people(SHOW, never).unwrap();
    for way in [key(), Way::Agent] {
        for trial in [false, true] {
            let answer = catalogue
                .run(
                    &host,
                    caller(way.clone()),
                    "system.show",
                    call(json!({})),
                    trial,
                )
                .await;
            let Err(Refusal::NeedsConsent(error)) = answer else {
                panic!("{way:?} was not refused");
            };
            assert_eq!(error.code, "action.for_people_only");
        }
    }
}
