//! The audit log. It is only added to: nothing here changes or removes an entry.

use bh_model::audit::{AuditEntry, AuditLine};

use crate::connect::{Db, text};
use crate::error::DbError;
use crate::json;

/// How many entries one page holds.
pub const AUDIT_PAGE: usize = 200;

const ADD: &str = r#"insert into bh_audit (id, user_id, who, way, access_key, came_from, action,
        target_kind, target_id, trial, failed, before, after)
    select $1::uuid, given."user", given.who, given.way, given.key, given."from", given.action,
        given.target->>'kind', given.target->>'id', given.trial, given.failed,
        coalesce(given.before, 'null'::jsonb), coalesce(given.after, 'null'::jsonb)
    from jsonb_to_record($2::jsonb) as given("user" uuid, who text, way text, key text,
        "from" text, action text, target jsonb, trial boolean, failed text, before jsonb,
        after jsonb)
    on conflict (id) do nothing"#;

const PAGE: &str = "select jsonb_build_object('number', number,
        'at', floor(extract(epoch from happened_at) * 1000)::bigint,
        'entry', jsonb_build_object('user', user_id, 'who', who, 'way', way, 'key', access_key,
            'from', came_from, 'action', action,
            'target', case when target_kind is not null
                then jsonb_build_object('kind', target_kind, 'id', target_id) end,
            'trial', trial, 'failed', failed, 'before', before, 'after', after))::text
    from bh_audit where number < $1::bigint order by number desc limit $2::bigint";

impl Db {
    pub async fn add_audit(&self, entry: &AuditEntry) -> Result<(), DbError> {
        // The id is asked for first, so that an entry is there once, also when the connection is
        // lost and the statement runs again.
        let id = self.new_uuid().await?;
        let entry = json::write(entry)?;
        self.rows(ADD, &[&id, &entry]).await.map(drop)
    }

    /// One page, the newest first. `before` is the number of the last entry of the page before.
    pub async fn audit(&self, before: Option<i64>) -> Result<Vec<AuditLine>, DbError> {
        let before = before.unwrap_or(i64::MAX).to_string();
        let limit = AUDIT_PAGE.to_string();
        let rows = self.rows(PAGE, &[&before, &limit]).await?;
        rows.iter()
            .map(|row| json::read("the audit log", text(row, 0)?))
            .collect()
    }
}
