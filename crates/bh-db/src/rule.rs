//! The rules. Every recording server gets all of them.

use bh_model::id::RuleId;
use bh_model::rule::Rule;

use crate::connect::{Db, text};
use crate::error::DbError;
use crate::json;

/// A row of `bh_rule` as `bh_model::rule::Rule`.
macro_rules! rule_json {
    () => {
        "jsonb_build_object('id', bh_rule.id, 'name', bh_rule.name, 'is_on', bh_rule.is_on,
            'cameras', bh_rule.cameras, 'but_not', bh_rule.but_not, 'while', bh_rule.lasts,
            'record', bh_rule.record)"
    };
}
pub(crate) use rule_json;

const ALL: &str = concat!(
    "select ",
    rule_json!(),
    "::text from bh_rule order by name, id limit 1000"
);

const BY_ID: &str = concat!(
    "select ",
    rule_json!(),
    "::text from bh_rule where id = $1::uuid"
);

const SAVE: &str = r#"with raised as (
        update bh_revision set value = value + 1 where value = $1::bigint returning value
    ), given as (
        select * from jsonb_to_record($2::jsonb) as given(id uuid, name text, is_on boolean,
            cameras jsonb, but_not jsonb, "while" text, record jsonb)
    ), saved as (
        insert into bh_rule (id, name, is_on, cameras, but_not, lasts, record, revision)
        select given.id, given.name, given.is_on, given.cameras, given.but_not, given."while",
            given.record, raised.value
        from given, raised
        on conflict (id) do update set
            name = excluded.name,
            is_on = excluded.is_on,
            cameras = excluded.cameras,
            but_not = excluded.but_not,
            lasts = excluded.lasts,
            record = excluded.record,
            revision = excluded.revision
    )
    select value from raised"#;

const REMOVE: &str = "with raised as (
        update bh_revision set value = value + 1 where value = $1::bigint returning value
    ), noted as (
        insert into bh_gone (server_id, kind, id, revision)
        select bh_server.id, 'rule', bh_rule.id, raised.value
        from bh_server, bh_rule, raised where bh_rule.id = $2::uuid
        on conflict (server_id, kind, id) do update
            set revision = excluded.revision, noted_at = now()
    ), unreported as (
        delete from bh_applied using raised
        where bh_applied.kind = 'rule' and bh_applied.id = $2::uuid
    ), removed as (
        delete from bh_rule using raised where bh_rule.id = $2::uuid returning bh_rule.id
    )
    select (select count(*) from removed) from raised";

impl Db {
    /// Ordered by name, at most 1,000.
    pub async fn rules(&self) -> Result<Vec<Rule>, DbError> {
        let rows = self.rows(ALL, &[]).await?;
        rows.iter()
            .map(|row| json::read("the rule", text(row, 0)?))
            .collect()
    }

    pub async fn rule(&self, id: &RuleId) -> Result<Option<Rule>, DbError> {
        let rows = self.rows(BY_ID, &[id.as_str()]).await?;
        rows.first()
            .map(|row| json::read("the rule", text(row, 0)?))
            .transpose()
    }

    /// Adds the rule or replaces the one with its id.
    pub async fn save_rule(&self, rule: &Rule) -> Result<(), DbError> {
        let rule = json::write(rule)?;
        self.raising(SAVE, &[&rule]).await.map(drop)
    }

    /// Whether there was one to remove.
    pub async fn remove_rule(&self, id: &RuleId) -> Result<bool, DbError> {
        self.removing(REMOVE, id.as_str()).await
    }
}
