//! A database of an earlier version, with rows in it, brought to this one.

use bh_db::Db;
use bh_model::access::Scope;
use bh_model::registration::RegistrationState;

use super::{plain, with_database};

const PLACES_AND_ACCESS: &str = include_str!("../../migrations/0003_places_and_access.sql");

/// What a system with two users, a session and three servers looked like before 0003.
const BEFORE: &str = "
    create table bh_migration (
        version int primary key,
        applied_at timestamptz not null default now()
    );
    insert into bh_migration (version) values (1), (2);
    insert into bh_user (id, name, name_key, password_hash, role) overriding system value
        values (1, 'Admin', 'admin', 'hash one', 'administrator');
    insert into bh_user (name, name_key, password_hash, role)
        values ('Second', 'second', 'hash two', 'administrator');
    insert into bh_session (token_hash, user_id, expires_at)
        values ('one', 1, now() + interval '1 hour'), ('two', 2, now() + interval '1 hour');
    insert into bh_registration (id, name, role, address, version, fingerprint, state) values
        ('0f8fad5b-d9cb-469f-a165-70867728950e', 'rec-01.vms.example', 'active',
            '192.0.2.1:8443', '0.1.0', repeat('ab', 32), 'accepted'),
        ('7c9e6679-7425-40de-944b-e07fc1f90ae7', 'rec-02.vms.example', 'failover',
            '192.0.2.2:8443', '0.1.0', repeat('cd', 32), 'pending'),
        ('16fd2706-8baf-433b-82eb-8c7fada847da', repeat('z', 253), 'active',
            '192.0.2.3:8443', '0.1.0', repeat('ef', 32), 'rejected');";

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn users_sessions_and_servers_are_carried_over() {
    with_database(|options| async move {
        let admin = plain(&options).await;
        for sql in [
            include_str!("../../migrations/0001_base.sql"),
            include_str!("../../migrations/0002_users.sql"),
            BEFORE,
        ] {
            admin.batch_execute(sql).await.unwrap();
        }
        let db = Db::connect(options).await.unwrap();
        db.migrate().await.unwrap();
        check(&db).await;

        // Running the file once more does no harm.
        let ids = db.user_login("admin").await.unwrap();
        admin.batch_execute(PLACES_AND_ACCESS).await.unwrap();
        check(&db).await;
        assert_eq!(db.user_login("admin").await.unwrap(), ids);
    })
    .await;
}

async fn check(db: &Db) {
    assert_eq!(db.user_count().await.unwrap(), 2);
    for (name, hash, token) in [("admin", "hash one", "one"), ("second", "hash two", "two")] {
        let (user, stored) = db.user_login(name).await.unwrap().unwrap();
        assert_eq!(stored, hash);
        let session = db.session_user(token).await.unwrap();
        assert_eq!(session.as_ref(), Some(&user));
        let held = db.held_by(&user.id).await.unwrap();
        assert_eq!(held.len(), 1, "{held:?}");
        assert_eq!(held[0].scope, Scope::Installation);
    }
    let late = db.create_first_user("late", "hash late").await.unwrap();
    assert_eq!(late, None);

    let sites = db.sites().await.unwrap();
    assert_eq!(sites.len(), 1);
    let servers = db.servers().await.unwrap();
    assert_eq!(servers.len(), 3);
    for server in &servers {
        let is_accepted = server.state == RegistrationState::Accepted;
        assert_eq!(server.site.as_ref(), is_accepted.then_some(&sites[0].id));
        let host = server.host_name.as_str();
        assert_eq!(server.name.as_str(), &host[..host.len().min(64)]);
    }
    assert_eq!(
        servers[0].id.as_str(),
        "0f8fad5b-d9cb-469f-a165-70867728950e"
    );
}
