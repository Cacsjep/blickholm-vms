-- Storages, devices with their sensors and streams, rules, what the recording servers applied,
-- and the audit log. Every step looks first whether it was done.

-- One row. Every write of the configuration raises it in the same transaction, so revisions
-- become visible in their order; a sequence would not do that.
create table if not exists bh_revision (
    only_row boolean primary key default true check (only_row),
    value bigint not null,
    -- Whoever asks for the changes since an earlier revision gets everything: what was gone
    -- up to here is forgotten.
    forgotten bigint not null default 0
);
insert into bh_revision (value) values (1) on conflict do nothing;

create table if not exists bh_storage (
    id uuid primary key,
    server_id uuid not null references bh_server on delete cascade,
    name text not null,
    path text not null,
    days integer not null,
    limit_gb integer,
    reserve_gb integer not null,
    is_default boolean not null,
    revision bigint not null,
    constraint bh_storage_name_once unique (server_id, name),
    constraint bh_storage_path_once unique (server_id, path),
    -- Checked at the end of a statement, so that one statement can pass it on.
    constraint bh_storage_default_once exclude using btree (server_id with =)
        where (is_default) deferrable initially immediate
);

create table if not exists bh_device (
    id uuid primary key,
    -- A server that still has devices cannot be removed.
    server_id uuid not null references bh_server,
    name text not null,
    driver text not null,
    settings jsonb not null,
    address text not null,
    port integer,
    login text,
    -- Encrypted by the management server before it comes here.
    password bytea,
    is_on boolean not null,
    -- What the recording server found at the device.
    seen jsonb not null,
    revision bigint not null
);
-- An empty port means the usual ones, and two devices cannot both have them.
create unique index if not exists bh_device_address_once
    on bh_device (server_id, address, coalesce(port, 0));
create index if not exists bh_device_page on bh_device (server_id, name, id);

create table if not exists bh_sensor (
    id uuid primary key,
    device_id uuid not null references bh_device on delete cascade,
    number integer not null,
    driver_key text not null,
    name text not null,
    is_on boolean not null,
    -- Empty: the default storage of the server.
    storage_id uuid references bh_storage,
    revision bigint not null,
    -- Checked at the end of a statement, so that one can replace a sensor by another.
    constraint bh_sensor_number_once unique (device_id, number) deferrable initially immediate
);

create table if not exists bh_stream (
    id uuid primary key,
    sensor_id uuid not null references bh_sensor on delete cascade,
    driver_key text not null,
    name text not null,
    profile text not null,
    wish jsonb not null,
    always_runs boolean not null,
    offer jsonb not null,
    revision bigint not null,
    constraint bh_stream_key_once unique (sensor_id, driver_key) deferrable initially immediate,
    -- For the table below, whose rows then never name the stream of another sensor.
    constraint bh_stream_of_sensor unique (sensor_id, id)
);

-- A use without a row is chosen automatically.
create table if not exists bh_stream_use (
    sensor_id uuid not null references bh_sensor on delete cascade,
    use text not null,
    stream_id uuid not null,
    primary key (sensor_id, use),
    foreign key (sensor_id, stream_id) references bh_stream (sensor_id, id) on delete cascade
);

-- The rule the system comes with is stored only together with the table: once somebody deleted
-- it, nothing brings it back. bh-model has the same rule, and a test compares the two.
do $$
begin
    if to_regclass('bh_rule') is null then
        create table bh_rule (
            id uuid primary key,
            name text not null,
            is_on boolean not null,
            cameras jsonb not null,
            but_not jsonb not null,
            lasts text not null,
            record jsonb not null,
            revision bigint not null
        );
        insert into bh_rule (id, name, is_on, cameras, but_not, lasts, record, revision)
            values (gen_random_uuid(), 'Motion everywhere', true, '{"which":"any"}', '[]',
                'motion',
                '{"stream":"large","before":10,"after":10,"before_from":"same_stream",
                  "days":null,"storage":null,"sound":false,"metadata":true}',
                1);
    end if;
end
$$;

create table if not exists bh_gone (
    server_id uuid not null references bh_server on delete cascade,
    kind text not null,
    id uuid not null,
    revision bigint not null,
    noted_at timestamptz not null default now(),
    primary key (server_id, kind, id)
);

create table if not exists bh_applied (
    server_id uuid not null references bh_server on delete cascade,
    kind text not null,
    id uuid not null,
    revision bigint not null,
    report jsonb not null,
    primary key (server_id, kind, id)
);

-- Only added to. One table and no partitions: those would need somebody to make next month's.
create table if not exists bh_audit (
    number bigint generated always as identity primary key,
    -- Given by the writer, so that an entry sent twice is there once.
    id uuid not null constraint bh_audit_once unique,
    happened_at timestamptz not null default now(),
    user_id uuid,
    who text not null,
    way text not null,
    access_key text,
    came_from text,
    action text not null,
    target_kind text,
    target_id text,
    trial boolean not null,
    failed text,
    before jsonb not null,
    after jsonb not null
);
create index if not exists bh_audit_happened_at on bh_audit (happened_at);
create index if not exists bh_audit_target on bh_audit (target_kind, target_id, number);
