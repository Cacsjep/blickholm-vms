//! The part of the configuration one recording server works with, and what it reports back.

use bh_model::change::{Applied, ConfigChange, Gone, Put, Revision};
use bh_model::id::{DeviceId, Kind, ServerId};
use tokio_postgres::Row;

use crate::connect::{Db, bytes, text};
use crate::device::{device_json, sensor_json, stream_json};
use crate::error::DbError;
use crate::json;
use crate::rule::rule_json;
use crate::storage::storage_json;

/// What changed for one recording server.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerPart {
    pub change: ConfigChange,
    /// The encrypted passwords of the devices in `change.put`, as they were stored. They are
    /// apart, because `change` can be shown and logged.
    pub passwords: Vec<(DeviceId, Vec<u8>)>,
}

/// More than any recording server can have; a part that is cut would switch cameras off.
const MOST: usize = 100_000;

// One statement, so all of it is from the same moment. The first row says which revision that
// is. What others need comes before them: a sensor names its storage, a rule its sensors.
const PART: &str = concat!(
    "with asked as (
        select value, $2::bigint = 0 or $2::bigint < forgotten or $2::bigint > value as is_full
        from bh_revision
    ), since as (
        select case when is_full then 0 else $2::bigint end as revision, is_full from asked
    )
    select 0 as place, value::text, is_full::text, null::bytea from asked
    union all
    select 1, 'storage', ",
    storage_json!(),
    "::text, null from bh_storage, since
        where bh_storage.server_id = $1::uuid and bh_storage.revision > since.revision
    union all
    select 2, 'device', ",
    device_json!(),
    "::text, bh_device.password from bh_device, since
        where bh_device.server_id = $1::uuid and bh_device.revision > since.revision
    union all
    select 3, 'stream', ",
    stream_json!(),
    "::text, null
        from bh_device join bh_sensor on bh_sensor.device_id = bh_device.id
            join bh_stream on bh_stream.sensor_id = bh_sensor.id
            cross join since
        where bh_device.server_id = $1::uuid and bh_stream.revision > since.revision
    union all
    select 4, 'sensor', ",
    sensor_json!(),
    "::text, null
        from bh_device join bh_sensor on bh_sensor.device_id = bh_device.id cross join since
        where bh_device.server_id = $1::uuid and bh_sensor.revision > since.revision
    union all
    select 5, 'rule', ",
    rule_json!(),
    "::text, null from bh_rule, since where bh_rule.revision > since.revision
    union all
    select 6, bh_gone.kind, bh_gone.id::text, null from bh_gone, since
        where bh_gone.server_id = $1::uuid and bh_gone.revision > since.revision
            and not since.is_full
    order by place limit $3::bigint"
);

// Of two reports about the same thing in one call the later one counts. An older revision never
// replaces a newer one.
const SAVE_APPLIED: &str = "insert into bh_applied (server_id, kind, id, revision, report)
    select distinct on (report->>'kind', report->>'id') $1::uuid, report->>'kind',
        (report->>'id')::uuid, (report->>'revision')::bigint, report
    from jsonb_array_elements($2::jsonb) with ordinality as given(report, place)
    order by report->>'kind', report->>'id', place desc
    on conflict (server_id, kind, id) do update
        set revision = excluded.revision, report = excluded.report
        where bh_applied.revision <= excluded.revision";

const APPLIED: &str = "select report::text from bh_applied where server_id = $1::uuid
    order by kind, id limit 100000";

impl Db {
    /// What changed for this server after a revision: its storages, its devices with everything
    /// below them, and all rules. It is everything when `after` is 0, when what was gone since
    /// then is forgotten ([`Db::forget_gone`]), and when `after` was never reached here, as
    /// after a database was restored.
    pub async fn server_part(
        &self,
        server: &ServerId,
        after: Revision,
    ) -> Result<ServerPart, DbError> {
        let (after, limit) = (after.0.to_string(), (MOST + 1).to_string());
        let rows = self.rows(PART, &[server.as_str(), &after, &limit]).await?;
        if rows.len() > MOST {
            return Err(DbError::Other {
                said: format!("the recording server has more than {MOST} things"),
            });
        }
        let Some((head, things)) = rows.split_first() else {
            return Err(DbError::Other {
                said: "the table bh_revision has no row".to_owned(),
            });
        };
        let revision = text(head, 1)?.parse().map_err(|_| DbError::Other {
            said: "the revision is not a number".to_owned(),
        })?;
        let mut part = ServerPart {
            change: ConfigChange {
                revision: Revision(revision),
                full: text(head, 2)? == "true",
                put: Vec::new(),
                gone: Vec::new(),
            },
            passwords: Vec::new(),
        };
        for row in things {
            part.add(row)?;
        }
        Ok(part)
    }

    /// Stores what a recording server says became of things.
    pub async fn save_applied(
        &self,
        server: &ServerId,
        reports: &[Applied],
    ) -> Result<(), DbError> {
        let reports = json::write(&reports)?;
        let values: [&str; 2] = [server.as_str(), &reports];
        self.rows(SAVE_APPLIED, &values).await.map(drop)
    }

    /// The last report about each thing of this server.
    pub async fn applied(&self, server: &ServerId) -> Result<Vec<Applied>, DbError> {
        let rows = self.rows(APPLIED, &[server.as_str()]).await?;
        rows.iter()
            .map(|row| json::read("the report about", text(row, 0)?))
            .collect()
    }
}

impl ServerPart {
    fn add(&mut self, row: &Row) -> Result<(), DbError> {
        let place: i32 = row
            .try_get(0)
            .map_err(|error| DbError::from_query(&error))?;
        let (kind, body) = (text(row, 1)?, text(row, 2)?);
        let put = match place {
            1 => Put::Storage(json::read("the storage", body)?),
            2 => {
                let device: Box<bh_model::device::Device> = json::read("the device", body)?;
                if let Some(password) = bytes(row, 3)? {
                    self.passwords.push((device.id.clone(), password));
                }
                Put::Device(device)
            }
            3 => Put::Stream(json::read("the stream", body)?),
            4 => Put::Sensor(json::read("the sensor", body)?),
            5 => Put::Rule(json::read("the rule", body)?),
            _ => {
                self.change.gone.push(Gone {
                    kind: Kind::from_text(kind).ok_or_else(|| {
                        let said = format!("{kind:?} is not a kind of thing: it must be known.");
                        DbError::bad_value("the removed thing", body, &said)
                    })?,
                    id: body.to_owned(),
                });
                return Ok(());
            }
        };
        self.change.put.push(put);
        Ok(())
    }
}
