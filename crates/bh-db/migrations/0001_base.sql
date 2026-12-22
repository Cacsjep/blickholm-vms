-- What V1 stores: settings, and the recording servers that asked to join.

create table bh_setting (
    key text primary key,
    value text not null
);

-- One row for each recording server. Which values are valid is decided in bh-model, not here.
create table bh_registration (
    id text primary key,
    name text not null,
    role text not null,
    address text not null,
    version text not null,
    -- A server is recognised by its certificate, so two servers never share one.
    fingerprint text not null constraint bh_registration_fingerprint_once unique,
    state text not null
);
