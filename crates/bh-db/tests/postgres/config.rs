//! What a recording server is told, what it reports, and the audit log.

use bh_db::{AUDIT_PAGE, Db, SealedPassword, ServerPart};
use bh_model::action::Value;
use bh_model::audit::{AuditEntry, AuditTarget};
use bh_model::change::{Applied, AppliedState, Put, Revision};
use bh_model::choice::Choice;
use bh_model::error::ApiError;
use bh_model::id::{Kind, ServerId};
use bh_model::text::Word;

use super::devices::{storage, stored_server, tree};
use super::{migrated, plain, with_database};

async fn part(db: &Db, server: &ServerId, after: Revision) -> ServerPart {
    db.server_part(server, after).await.unwrap()
}

fn kinds(part: &ServerPart) -> Vec<&'static str> {
    let name = |put: &Put| match put {
        Put::Storage(_) => "storage",
        Put::Device(_) => "device",
        Put::Sensor(_) => "sensor",
        Put::Stream(_) => "stream",
        Put::Rule(_) => "rule",
    };
    part.change.put.iter().map(name).collect()
}

const WHOLE: [&str; 4] = ["device", "stream", "stream", "sensor"];

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_server_is_told_what_changed_for_it() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let one = stored_server(&db, "ab").await;
        let other = stored_server(&db, "cd").await;
        let start = part(&db, &one, Revision(0)).await;
        assert!(start.change.full);
        assert_eq!(kinds(&start), ["rule"]);

        let mut tree = tree(&db, &one, 20).await;
        let disk = storage(&db, &one, "A").await;
        db.save_storage(&disk).await.unwrap();
        tree.sensors[0].storage = Choice::This(disk.id.clone());
        db.save_device(&tree, SealedPassword::Set(b"sealed"))
            .await
            .unwrap();
        let added = part(&db, &one, start.change.revision).await;
        assert!(!added.change.full);
        let expected = [&["storage"][..], &WHOLE[..]].concat();
        assert_eq!(kinds(&added), expected);
        let password = (tree.device.id.clone(), b"sealed".to_vec());
        assert_eq!(added.passwords, [password]);
        let same = part(&db, &one, added.change.revision).await;
        assert!(same.change.put.is_empty() && same.change.gone.is_empty());
        let elsewhere = part(&db, &other, start.change.revision).await;
        assert!(elsewhere.change.put.is_empty(), "not for the other one");

        // It moves: gone for the one, new for the other, and its storage stays behind.
        tree.device.server = other.clone();
        db.save_device(&tree, SealedPassword::Keep).await.unwrap();
        let left = part(&db, &one, added.change.revision).await;
        assert!(left.change.put.is_empty());
        assert_eq!(left.change.gone.len(), 4);
        let came = part(&db, &other, start.change.revision).await;
        assert_eq!(kinds(&came), WHOLE);
        let moved = db.device(&tree.device.id).await.unwrap().unwrap();
        assert_eq!(moved.sensors[0].storage, Choice::Automatic);

        // And back: no longer gone.
        tree.device.server = one.clone();
        db.save_device(&tree, SealedPassword::Keep).await.unwrap();
        let back = part(&db, &one, added.change.revision).await;
        assert_eq!(kinds(&back), WHOLE);
        assert!(back.change.gone.is_empty());

        let rule = db.rules().await.unwrap().remove(0);
        db.remove_rule(&rule.id).await.unwrap();
        for server in [&one, &other] {
            let told = part(&db, server, back.change.revision).await;
            assert_eq!(told.change.gone.len(), 1);
            assert_eq!(told.change.gone[0].kind, Kind::Rule);
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn who_was_away_too_long_is_told_everything() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let server = stored_server(&db, "ab").await;
        let tree = tree(&db, &server, 20).await;
        db.save_device(&tree, SealedPassword::Clear).await.unwrap();
        let before = db.revision().await.unwrap();
        db.remove_device(&tree.device.id).await.unwrap();
        let now = db.revision().await.unwrap();
        db.forget_gone(30).await.unwrap();
        assert_eq!(part(&db, &server, before).await.change.gone.len(), 4);

        let admin = plain(&options).await;
        admin
            .batch_execute("update bh_gone set noted_at = now() - interval '31 days'")
            .await
            .unwrap();
        db.forget_gone(30).await.unwrap();
        db.forget_gone(30).await.unwrap();
        let told = part(&db, &server, before).await;
        assert!(told.change.full && told.change.gone.is_empty());
        assert_eq!(kinds(&told), ["rule"]);
        assert!(!part(&db, &server, now).await.change.full);
        let future = part(&db, &server, Revision(now.0 + 1)).await;
        assert!(future.change.full, "a revision that was never reached");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn writes_at_the_same_time_each_get_a_revision() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let server = stored_server(&db, "ab").await;
        let before = db.revision().await.unwrap();
        let mut writers = Vec::new();
        for last in 1..=5 {
            let own = Db::connect(options.clone()).await.unwrap();
            let tree = tree(&db, &server, last).await;
            writers.push(tokio::spawn(async move {
                own.save_device(&tree, SealedPassword::Clear).await
            }));
        }
        for writer in writers {
            writer.await.unwrap().unwrap();
        }
        assert_eq!(db.revision().await.unwrap().0, before.0 + 5);
        assert_eq!(db.devices(&server, None).await.unwrap().len(), 5);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn the_newest_report_about_a_thing_is_kept() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let server = stored_server(&db, "ab").await;
        let tree = tree(&db, &server, 20).await;
        db.save_device(&tree, SealedPassword::Clear).await.unwrap();
        let report = |revision: u64, state: AppliedState| Applied {
            kind: Kind::Device,
            id: tree.device.id.as_str().to_owned(),
            revision: Revision(revision),
            state,
        };
        let step = || Word::parse("sign_in").unwrap();
        let failed = report(
            3,
            AppliedState::Failed {
                step: Some(step()),
                error: ApiError::new("driver.net.unreachable", "Nothing answers."),
            },
        );
        let applying = report(3, AppliedState::Applying { step: step() });
        let both = [applying, failed.clone()];
        db.save_applied(&server, &both).await.unwrap();
        let kept = db.applied(&server).await.unwrap();
        assert_eq!(kept, std::slice::from_ref(&failed));
        let old = report(2, AppliedState::Applied);
        db.save_applied(&server, &[old]).await.unwrap();
        assert_eq!(db.applied(&server).await.unwrap(), [failed]);
        db.save_applied(&server, &[]).await.unwrap();

        db.remove_device(&tree.device.id).await.unwrap();
        assert!(db.applied(&server).await.unwrap().is_empty());
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn the_audit_log_is_read_by_page_from_the_newest() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let mut entry = AuditEntry {
            user: Some(db.new_id().await.unwrap()),
            who: "Jörg".to_owned(),
            way: "page".to_owned(),
            key: None,
            from: Some("192.0.2.9".to_owned()),
            action: "server.accept".to_owned(),
            target: Some(AuditTarget {
                kind: Kind::Server,
                id: "0f8fad5b-d9cb-469f-a165-70867728950e".to_owned(),
            }),
            trial: false,
            failed: None,
            before: Value::Null,
            after: Value::Object([("rate".to_owned(), Value::Whole(12))].into()),
        };
        for _ in 0..=AUDIT_PAGE {
            db.add_audit(&entry).await.unwrap();
        }
        entry.user = None;
        entry.target = None;
        entry.failed = Some("access.denied".to_owned());
        db.add_audit(&entry).await.unwrap();

        let first = db.audit(None).await.unwrap();
        assert_eq!(first.len(), AUDIT_PAGE);
        assert_eq!(first[0].entry, entry);
        assert!(first[0].at > 1_700_000_000_000);
        assert!(first.windows(2).all(|two| two[0].number > two[1].number));
        let rest = db.audit(first.last().map(|line| line.number)).await;
        let rest = rest.unwrap();
        assert_eq!(rest.len(), 2);
        assert_eq!(rest[0].entry.who, "Jörg");
        assert_eq!(rest[0].entry.after, first[1].entry.after);
    })
    .await;
}
