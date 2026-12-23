-- Access keys, with which programs sign in as a user, and what such a program wants to change and
-- a person has to confirm first.

create table if not exists bh_access_key (
    id uuid primary key default gen_random_uuid(),
    user_id uuid not null references bh_user on delete cascade,
    name text not null,
    -- The name in lower case, as for users.
    name_key text not null,
    -- Never the key itself.
    token_hash text not null constraint bh_access_key_token_once unique,
    made_at timestamptz not null default now(),
    ends_at timestamptz not null,
    last_used_at timestamptz,
    constraint bh_access_key_name_once unique (user_id, name_key)
);

create table if not exists bh_plan (
    id uuid primary key,
    -- No foreign key: a plan is still shown when its key is gone.
    key_id uuid not null,
    key_name text not null,
    user_id uuid not null references bh_user on delete cascade,
    action text not null,
    kind text,
    targets jsonb not null,
    -- The inputs without their secrets, to be shown.
    inputs jsonb not null,
    -- All inputs, sealed by the service. Empty as soon as the plan has ended.
    sealed bytea,
    shown jsonb not null,
    version bigint not null default 1,
    state text not null default 'waiting'
        constraint bh_plan_state_known
        check (state in ('waiting', 'confirmed', 'refused', 'expired')),
    made_at timestamptz not null default now(),
    ends_at timestamptz not null,
    ended_at timestamptz,
    ended_by text,
    -- Which call ended it, so that the same call may ask twice.
    claim uuid,
    results jsonb
);

create index if not exists bh_plan_waiting on bh_plan (key_id) where state = 'waiting';
create index if not exists bh_plan_made_at on bh_plan (made_at);
