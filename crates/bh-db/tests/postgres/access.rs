//! Sites, groups, roles, grants, and what a user holds.

use bh_db::Db;
use bh_model::access::{BuiltInRole, Held, Right, Scope, may};
use bh_model::id::GroupId;
use bh_model::site::line;

use super::{migrated, plain, with_database};

/// The group that is there from the start.
pub async fn administrators(db: &Db) -> GroupId {
    let groups = db.user_groups().await.unwrap();
    groups.into_iter().find(|group| group.built_in).unwrap().id
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_new_database_has_a_site_and_administrators_of_everything() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let sites = db.sites().await.unwrap();
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].name.as_str(), "Main site");
        assert_eq!(sites[0].parent, None);

        let groups = db.user_groups().await.unwrap();
        let roles = db.roles().await.unwrap();
        let grants = db.grants().await.unwrap();
        assert_eq!((groups.len(), roles.len(), grants.len()), (1, 1, 1));
        assert!(groups[0].built_in);
        assert_eq!(roles[0].built_in, BuiltInRole::Administrator);
        assert_eq!(grants[0].group, groups[0].id);
        assert_eq!(grants[0].role, roles[0].id);
        assert_eq!(grants[0].scope, Scope::Installation);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_user_holds_what_their_groups_were_given() {
    with_database(|options| async move {
        let db = migrated(&options).await;
        let admin = plain(&options).await;
        admin
            .batch_execute(
                "insert into bh_user_group (name, name_key) values ('North', 'north');
                 insert into bh_site (name, parent_id) select 'North', id from bh_site;
                 insert into bh_grant (group_id, role_id, site_id)
                     select bh_user_group.id, bh_role.id, bh_site.id
                     from bh_user_group, bh_role, bh_site
                     where bh_user_group.name = 'North' and bh_site.name = 'North'",
            )
            .await
            .unwrap();
        let groups = db.user_groups().await.unwrap();
        let north = groups.iter().find(|group| !group.built_in).unwrap();
        let user = db.create_user("one", "hash", &north.id).await.unwrap();
        let sites = db.sites().await.unwrap();
        let id_of = |name: &str| {
            let found = sites.iter().find(|site| site.name.as_str() == name);
            found.unwrap().id.clone()
        };

        let held = db.held_by(&user.id).await.unwrap();
        let expected = Held {
            role: BuiltInRole::Administrator,
            scope: Scope::Site(id_of("North")),
        };
        assert_eq!(held, [expected]);
        let there = line(&sites, &id_of("North"));
        assert_eq!(there, [id_of("North"), id_of("Main site")]);
        assert!(may(&held, Right::Operate, &there));
        assert!(!may(&held, Right::Operate, &[id_of("Main site")]));

        admin
            .batch_execute("delete from bh_group_member")
            .await
            .unwrap();
        assert!(db.held_by(&user.id).await.unwrap().is_empty());
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_grant_names_exactly_one_place() {
    with_database(|options| async move {
        migrated(&options).await;
        let admin = plain(&options).await;
        for change in [
            "update bh_grant set installation = false",
            "update bh_grant set site_id = (select id from bh_site)",
        ] {
            assert!(admin.batch_execute(change).await.is_err(), "{change}");
        }
    })
    .await;
}
