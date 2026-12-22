-- The users who sign in on the page, and their sessions.

create table bh_user (
    -- 1 is kept for the first user: two set-ups at once meet at this key, and one of them wins.
    id bigint generated always as identity (start with 2) primary key,
    name text not null,
    -- The name in lower case: names that differ only in case are the same user.
    name_key text not null constraint bh_user_name_once unique,
    password_hash text not null,
    role text not null,
    created_at timestamptz not null default now()
);

create table bh_session (
    -- Never the token itself.
    token_hash text primary key,
    user_id bigint not null references bh_user on delete cascade,
    created_at timestamptz not null default now(),
    -- expires_at - last_seen is always the length the session was created with.
    last_seen timestamptz not null default now(),
    expires_at timestamptz not null
);

create index bh_session_expires_at on bh_session (expires_at);
