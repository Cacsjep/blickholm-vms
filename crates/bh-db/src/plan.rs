//! What programs asked for and people have to confirm.

use bh_model::action::Value;
use bh_model::id::{PlanId, UserId};
use bh_model::plan::{MAX_WAITING, NewPlan, Plan, PlanDetail, PlanState, WAITS_DAYS};

use crate::connect::{Db, bytes, text};
use crate::device::hex;
use crate::error::DbError;
use crate::json;

/// The columns of `bh_model::plan::Plan`, as arguments of `jsonb_build_object`. A plan whose time
/// is over has expired, also before [`TIDY`] writes it down.
macro_rules! plan_fields {
    () => {
        "'id', bh_plan.id,
            'state', case when bh_plan.state = 'waiting' and bh_plan.ends_at <= now()
                then 'expired' else bh_plan.state end,
            'user', jsonb_build_object('id', bh_user.id, 'name', bh_user.name),
            'key', bh_plan.key_name, 'action', bh_plan.action, 'kind', bh_plan.kind,
            'count', jsonb_array_length(bh_plan.targets), 'version', bh_plan.version,
            'made_at', floor(extract(epoch from bh_plan.made_at) * 1000)::bigint,
            'ends_at', floor(extract(epoch from bh_plan.ends_at) * 1000)::bigint,
            'ended_at', floor(extract(epoch from bh_plan.ended_at) * 1000)::bigint,
            'ended_by', bh_plan.ended_by"
    };
}

const LIST: &str = concat!(
    "select jsonb_build_object(",
    plan_fields!(),
    ")::text from bh_plan join bh_user on bh_user.id = bh_plan.user_id
    order by bh_plan.state = 'waiting' desc, bh_plan.user_id = $1::uuid desc,
        bh_plan.made_at desc, bh_plan.id limit 500"
);

const BY_ID: &str = concat!(
    "select jsonb_build_object(",
    plan_fields!(),
    ", 'targets', bh_plan.targets, 'with', bh_plan.inputs, 'shown', bh_plan.shown,
        'results', bh_plan.results)::text
    from bh_plan join bh_user on bh_user.id = bh_plan.user_id where bh_plan.id = $1::uuid"
);

const TARGETS: &str = "select jsonb_array_elements_text(targets) from bh_plan where id = $1::uuid";

const TIDY: &str = "with old as (
        delete from bh_plan where ends_at < now() - interval '30 days'
    )
    update bh_plan set state = 'expired', ended_at = ends_at, sealed = null
        where state = 'waiting' and ends_at <= now() and ends_at >= now() - interval '30 days'";

// Two at once can both see one place left. The limit is there to keep a program from flooding
// people, so one plan more does no harm.
const ADD: &str = r#"insert into bh_plan (id, key_id, key_name, user_id, action, kind, targets,
        inputs, shown, sealed, ends_at)
    select given.id, bh_access_key.id, bh_access_key.name, given."user", given.action, given.kind,
        given.targets, given."with", given.shown, decode($2, 'hex'),
        now() + make_interval(secs => $3::double precision * 86400)
    from jsonb_to_record($1::jsonb) as given(id uuid, key uuid, "user" uuid, action text,
            kind text, targets jsonb, "with" jsonb, shown jsonb)
        join bh_access_key on bh_access_key.id = given.key
    where (select count(*) from bh_plan as other where other.key_id = given.key
        and other.id <> given.id and other.state = 'waiting' and other.ends_at > now())
        < $4::bigint
    on conflict (id) do update set action = bh_plan.action
    returning id::text"#;

const SEALED: &str = "select sealed from bh_plan
    where id = $1::uuid and state = 'waiting' and ends_at > now()";

const SHOW_AGAIN: &str = "update bh_plan set shown = $2::jsonb, version = version + 1
    where id = $1::uuid and state = 'waiting' and version = $3::bigint";

const DECIDE: &str = "update bh_plan
    set state = $2, ended_at = now(), ended_by = $3, claim = $4::uuid, sealed = null
    where id = $1::uuid and version = $5::bigint
        and ((state = 'waiting' and ends_at > now()) or claim = $4::uuid)
    returning id::text";

const RESULTS: &str = "update bh_plan set results = $2::jsonb where id = $1::uuid";

impl Db {
    /// The plans of all users, at most 500: those that wait first, among them those of the keys
    /// of `user`, so that no others push them out; then the newest.
    pub async fn plans(&self, user: &UserId) -> Result<Vec<Plan>, DbError> {
        self.rows(TIDY, &[]).await?;
        let rows = self.rows(LIST, &[user.as_str()]).await?;
        rows.iter()
            .map(|row| json::read("the plan", text(row, 0)?))
            .collect()
    }

    pub async fn plan(&self, id: &PlanId) -> Result<Option<PlanDetail>, DbError> {
        let rows = self.rows(BY_ID, &[id.as_str()]).await?;
        rows.first()
            .map(|row| json::read("the plan", text(row, 0)?))
            .transpose()
    }

    /// The ids it would be done to. The list of plans has only their count, because there may be
    /// thousands of them.
    pub async fn plan_targets(&self, id: &PlanId) -> Result<Vec<String>, DbError> {
        let rows = self.rows(TARGETS, &[id.as_str()]).await?;
        rows.iter()
            .map(|row| text(row, 0).map(str::to_owned))
            .collect()
    }

    /// Stores a plan that waits. `sealed` holds all inputs. `false`: [`MAX_WAITING`] plans of its
    /// key wait already, or the key has ended.
    pub async fn add_plan(&self, plan: &NewPlan, sealed: &[u8]) -> Result<bool, DbError> {
        self.rows(TIDY, &[]).await?;
        let (plan, sealed) = (json::write(plan)?, hex(sealed));
        let (days, most) = (WAITS_DAYS.to_string(), MAX_WAITING.to_string());
        let rows = self.rows(ADD, &[&plan, &sealed, &days, &most]).await?;
        Ok(!rows.is_empty())
    }

    /// The sealed inputs of a plan that still waits.
    pub async fn plan_inputs(&self, id: &PlanId) -> Result<Option<Vec<u8>>, DbError> {
        let rows = self.rows(SEALED, &[id.as_str()]).await?;
        Ok(rows.first().map(|row| bytes(row, 0)).transpose()?.flatten())
    }

    /// Takes the place of what version `version` showed.
    pub async fn show_plan_again(
        &self,
        id: &PlanId,
        version: i64,
        shown: &Value,
    ) -> Result<(), DbError> {
        let (shown, version) = (json::write(shown)?, version.to_string());
        self.rows(SHOW_AGAIN, &[id.as_str(), &shown, &version])
            .await
            .map(drop)
    }

    /// Ends a plan that waits. Of several calls at once exactly one gets `true`, and nobody
    /// who saw another version of it.
    pub async fn decide_plan(
        &self,
        id: &PlanId,
        version: i64,
        state: PlanState,
        by: &str,
    ) -> Result<bool, DbError> {
        let (claim, version) = (self.new_uuid().await?, version.to_string());
        let values: [&str; 5] = [id.as_str(), state.as_str(), by, &claim, &version];
        Ok(!self.rows(DECIDE, &values).await?.is_empty())
    }

    pub async fn save_plan_results(&self, id: &PlanId, results: &Value) -> Result<(), DbError> {
        let results = json::write(results)?;
        self.rows(RESULTS, &[id.as_str(), &results]).await.map(drop)
    }
}
