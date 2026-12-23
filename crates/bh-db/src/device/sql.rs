//! The statements for devices. `$1` of those that write is explained at `Db::raising`.

/// A row of `bh_device` as `bh_model::device::Device`, without the password.
macro_rules! device_json {
    () => {
        "jsonb_build_object('id', bh_device.id, 'server', bh_device.server_id,
            'name', bh_device.name, 'driver', bh_device.driver, 'settings', bh_device.settings,
            'address', bh_device.address, 'port', bh_device.port, 'login', bh_device.login,
            'is_on', bh_device.is_on, 'seen', bh_device.seen)"
    };
}

/// A row of `bh_sensor` with its uses as `bh_model::device::Sensor`.
macro_rules! sensor_json {
    () => {
        "jsonb_build_object('id', bh_sensor.id, 'device', bh_sensor.device_id,
            'number', bh_sensor.number, 'key', bh_sensor.driver_key, 'name', bh_sensor.name,
            'is_on', bh_sensor.is_on, 'storage', bh_sensor.storage_id,
            'uses', coalesce((select jsonb_object_agg(bh_stream_use.use, bh_stream_use.stream_id)
                from bh_stream_use where bh_stream_use.sensor_id = bh_sensor.id), '{}'::jsonb))"
    };
}

/// A row of `bh_stream` as `bh_model::stream::Stream`.
macro_rules! stream_json {
    () => {
        "jsonb_build_object('id', bh_stream.id, 'sensor', bh_stream.sensor_id,
            'key', bh_stream.driver_key, 'name', bh_stream.name, 'kind', bh_stream.kind,
            'profile', bh_stream.profile, 'wish', bh_stream.wish,
            'always_runs', bh_stream.always_runs, 'offer', bh_stream.offer)"
    };
}

pub(crate) use {device_json, sensor_json, stream_json};

pub(super) const PAGE: &str = concat!(
    "select ",
    device_json!(),
    "::text from bh_device
        where server_id = $1::uuid and ($3 = '' or (name, id) > ($2, nullif($3, '')::uuid))
        order by name, id limit $4::bigint"
);

pub(super) const TREE: &str = concat!(
    "select ",
    device_json!(),
    "::text,
        (select coalesce(jsonb_agg(",
    sensor_json!(),
    " order by bh_sensor.number), '[]'::jsonb)::text
            from bh_sensor where bh_sensor.device_id = bh_device.id),
        (select coalesce(jsonb_agg(",
    stream_json!(),
    " order by bh_sensor.number, bh_stream.name, bh_stream.id), '[]'::jsonb)::text
            from bh_stream join bh_sensor on bh_sensor.id = bh_stream.sensor_id
            where bh_sensor.device_id = bh_device.id)
        from bh_device where bh_device.id = $1::uuid"
);

pub(super) const PASSWORD: &str = "select password from bh_device where id = $1::uuid";

/// Everything that is stored below the device `$2`, and the server that has it.
macro_rules! stored {
    ($id:literal) => {
        concat!(
            "select bh_device.server_id, 'device' as kind, bh_device.id
                from bh_device where bh_device.id = ",
            $id,
            " union all
            select bh_device.server_id, 'sensor', bh_sensor.id
                from bh_device join bh_sensor on bh_sensor.device_id = bh_device.id
                where bh_device.id = ",
            $id,
            " union all
            select bh_device.server_id, 'stream', bh_stream.id
                from bh_device join bh_sensor on bh_sensor.device_id = bh_device.id
                    join bh_stream on bh_stream.sensor_id = bh_sensor.id
                where bh_device.id = ",
            $id
        )
    };
}

/// Remembers the rows of `lost` as gone, and drops what was reported about them.
macro_rules! note_lost {
    () => {
        "noted as (
            insert into bh_gone (server_id, kind, id, revision)
            select server_id, kind, id, value from lost
            on conflict (server_id, kind, id) do update
                set revision = excluded.revision, noted_at = now()
        ), unreported as (
            delete from bh_applied using lost
            where bh_applied.server_id = lost.server_id and bh_applied.kind = lost.kind
                and bh_applied.id = lost.id
        )"
    };
}

// All parts see the rows as they were before the statement. A thing is lost for the server that
// had it when the device moves, or when it is no longer below the device.
pub(super) const SAVE: &str = concat!(
    "with raised as (
        update bh_revision set value = value + 1 where value = $1::bigint returning value
    ), device as (
        select * from jsonb_to_record($2::jsonb) as given(id uuid, server uuid, name text,
            driver text, settings jsonb, address text, port integer, login text, is_on boolean,
            seen jsonb)
    ), sensor as (
        select * from jsonb_to_recordset($3::jsonb) as given(id uuid, number integer, key text,
            name text, is_on boolean, storage uuid, uses jsonb)
    ), stream as (
        select * from jsonb_to_recordset($4::jsonb) as given(id uuid, sensor uuid, key text,
            name text, kind text, profile text, wish jsonb, always_runs boolean, offer jsonb)
    ), wanted_use as (
        select sensor.id as sensor_id, one.key as use, one.value::uuid as stream_id
        from sensor cross join lateral jsonb_each_text(sensor.uses) as one
        where one.value is not null
    ), stored as (",
    stored!("(select id from device)"),
    "), lost as (
        select stored.server_id, stored.kind, stored.id, raised.value
        from stored, device, raised
        where stored.server_id <> device.server
            or (stored.kind = 'sensor' and stored.id not in (select id from sensor))
            or (stored.kind = 'stream' and stored.id not in (select id from stream))
    ), ",
    note_lost!(),
    ", back as (
        delete from bh_gone using device, raised
        where bh_gone.server_id = device.server and bh_gone.id in (
            select id from device union all select id from sensor union all select id from stream)
    ), dropped_uses as (
        delete from bh_stream_use using raised
        where bh_stream_use.sensor_id in (select id from sensor) and not exists (
            select 1 from wanted_use
            where wanted_use.sensor_id = bh_stream_use.sensor_id
                and wanted_use.use = bh_stream_use.use)
    ), dropped_streams as (
        delete from bh_stream using lost
        where lost.kind = 'stream' and bh_stream.id = lost.id
            and bh_stream.id not in (select id from stream)
    ), dropped_sensors as (
        delete from bh_sensor using lost
        where lost.kind = 'sensor' and bh_sensor.id = lost.id
            and bh_sensor.id not in (select id from sensor)
    ), saved_device as (
        insert into bh_device (id, server_id, name, driver, settings, address, port, login,
            password, is_on, seen, revision)
        select device.id, device.server, device.name, device.driver, device.settings,
            device.address, device.port, device.login,
            case $5 when 'set' then decode($6, 'hex') end, device.is_on, device.seen,
            raised.value
        from device, raised
        on conflict (id) do update set
            server_id = excluded.server_id,
            name = excluded.name,
            driver = excluded.driver,
            settings = excluded.settings,
            address = excluded.address,
            port = excluded.port,
            login = excluded.login,
            password = case $5 when 'keep' then bh_device.password else excluded.password end,
            is_on = excluded.is_on,
            revision = excluded.revision
    ), saved_sensors as (
        insert into bh_sensor (id, device_id, number, driver_key, name, is_on, storage_id,
            revision)
        select sensor.id, device.id, sensor.number, sensor.key, sensor.name, sensor.is_on,
            (select bh_storage.id from bh_storage
                where bh_storage.id = sensor.storage and bh_storage.server_id = device.server),
            raised.value
        from sensor, device, raised
        on conflict (id) do update set
            number = excluded.number,
            driver_key = excluded.driver_key,
            name = excluded.name,
            is_on = excluded.is_on,
            storage_id = excluded.storage_id,
            revision = excluded.revision
    ), saved_streams as (
        insert into bh_stream (id, sensor_id, driver_key, name, kind, profile, wish,
            always_runs, offer, revision)
        select stream.id, stream.sensor, stream.key, stream.name, stream.kind, stream.profile,
            stream.wish, stream.always_runs, stream.offer, raised.value
        from stream, raised
        on conflict (id) do update set
            driver_key = excluded.driver_key,
            name = excluded.name,
            kind = excluded.kind,
            profile = excluded.profile,
            wish = excluded.wish,
            always_runs = excluded.always_runs,
            revision = excluded.revision
    ), saved_uses as (
        insert into bh_stream_use (sensor_id, use, stream_id)
        select wanted_use.sensor_id, wanted_use.use, wanted_use.stream_id
        from wanted_use, raised
        on conflict (sensor_id, use) do update set stream_id = excluded.stream_id
    )
    select value from raised"
);

// The offers come as pairs of the id and the offer. Without a difference the counter stays as it
// is, and 0 says that there was nothing to do.
pub(super) const SAVE_SEEN: &str = "with offered as (
        select (one->>0)::uuid as id, one->1 as offer
        from jsonb_array_elements($4::jsonb) as one
    ), differing as (
        select bh_stream.id, offered.offer
        from offered join bh_stream on bh_stream.id = offered.id
            join bh_sensor on bh_sensor.id = bh_stream.sensor_id
        where bh_sensor.device_id = $2::uuid and bh_stream.offer <> offered.offer
    ), changed as (
        select 1 from bh_device where id = $2::uuid and seen <> $3::jsonb
        union all
        select 1 from differing
    ), raised as (
        update bh_revision set value = value + 1
        where value = $1::bigint and exists (select 1 from changed)
        returning value
    ), saved_device as (
        update bh_device set seen = $3::jsonb, revision = raised.value
        from raised where bh_device.id = $2::uuid and bh_device.seen <> $3::jsonb
    ), saved_streams as (
        update bh_stream set offer = differing.offer, revision = raised.value
        from raised, differing where bh_stream.id = differing.id
    )
    select value from raised
    union all
    select 0 where not exists (select 1 from changed)";

pub(super) const REMOVE: &str = concat!(
    "with raised as (
        update bh_revision set value = value + 1 where value = $1::bigint returning value
    ), lost as (
        select stored.server_id, stored.kind, stored.id, raised.value
        from (",
    stored!("$2::uuid"),
    ") as stored, raised
    ), ",
    note_lost!(),
    ", removed as (
        delete from bh_device using raised where bh_device.id = $2::uuid returning bh_device.id
    )
    select (select count(*) from removed) from raised"
);
