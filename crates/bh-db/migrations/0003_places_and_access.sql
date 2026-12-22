-- Sites, user groups, roles and grants; ids of servers and users become uuid. Every step looks
-- first whether it was done, so that running the file again changes nothing.

create table if not exists bh_site (
    id uuid primary key default gen_random_uuid(),
    name text not null,
    parent_id uuid references bh_site
);

insert into bh_site (name)
    select 'Main site' where not exists (select 1 from bh_site);

-- What was a registration is a server.
do $$
begin
    if to_regclass('bh_registration') is not null then
        alter table bh_registration rename to bh_server;
        alter table bh_server rename constraint bh_registration_pkey to bh_server_pkey;
        alter table bh_server
            rename constraint bh_registration_fingerprint_once to bh_server_fingerprint_once;
        alter table bh_server alter column id type uuid using id::uuid;
        -- What the server reports; `name` is from now on what people call it.
        alter table bh_server rename column name to host_name;
    end if;
end
$$;

alter table bh_server add column if not exists name text;
-- A host name can be longer than the 64 characters of a display name.
update bh_server set name = left(host_name, 64) where name is null;
alter table bh_server alter column name set not null;

-- Empty until the server is accepted.
alter table bh_server add column if not exists site_id uuid references bh_site;
update bh_server
    set site_id = (select id from bh_site order by name, id limit 1)
    where state = 'accepted' and site_id is null;

-- The number of a user becomes a uuid, and the sessions follow, so nobody is signed out.
do $$
begin
    if exists (
        select 1 from information_schema.columns
        where table_schema = current_schema() and table_name = 'bh_user'
            and column_name = 'id' and data_type = 'bigint'
    ) then
        alter table bh_user add column new_id uuid not null default gen_random_uuid();
        -- Two set-ups at once meet at this constraint, and one of them wins. The fixed id 1 did
        -- that before. Empty for every user but the first.
        alter table bh_user add column is_first boolean
            constraint bh_user_first_once unique
            constraint bh_user_first_or_empty check (is_first);
        update bh_user set is_first = true where id = 1;

        alter table bh_session add column new_user_id uuid;
        update bh_session set new_user_id = bh_user.new_id
            from bh_user where bh_user.id = bh_session.user_id;

        -- Takes the foreign key with it.
        alter table bh_session drop column user_id;
        alter table bh_user drop column id;
        alter table bh_user rename column new_id to id;
        alter table bh_user add constraint bh_user_pkey primary key (id);
        alter table bh_session rename column new_user_id to user_id;
        alter table bh_session alter column user_id set not null;
        alter table bh_session add constraint bh_session_user_id_fkey
            foreign key (user_id) references bh_user on delete cascade;
    end if;
end
$$;

create table if not exists bh_user_group (
    id uuid primary key default gen_random_uuid(),
    name text not null,
    -- The name in lower case, as for users.
    name_key text not null constraint bh_user_group_name_once unique,
    -- Set for the group the product brings, which keeps it when people rename the group.
    built_in text constraint bh_user_group_built_in_once unique
);

create table if not exists bh_group_member (
    user_id uuid not null references bh_user on delete cascade,
    group_id uuid not null references bh_user_group on delete cascade,
    primary key (user_id, group_id)
);

create table if not exists bh_role (
    id uuid primary key default gen_random_uuid(),
    name text not null,
    name_key text not null constraint bh_role_name_once unique,
    -- What a built-in role allows is decided in bh-model.
    built_in text not null constraint bh_role_built_in_once unique
);

create table if not exists bh_grant (
    id uuid primary key default gen_random_uuid(),
    group_id uuid not null references bh_user_group on delete cascade,
    role_id uuid not null references bh_role on delete cascade,
    -- Exactly one kind of place. "Everywhere" is said and never follows from an empty column.
    installation boolean not null default false,
    site_id uuid references bh_site on delete cascade,
    constraint bh_grant_one_place check (installation <> (site_id is not null))
);

create unique index if not exists bh_grant_installation_once
    on bh_grant (group_id, role_id) where installation;
create unique index if not exists bh_grant_site_once on bh_grant (group_id, role_id, site_id);

insert into bh_user_group (name, name_key, built_in)
    values ('Administrators', 'administrators', 'administrators')
    on conflict do nothing;
insert into bh_role (name, name_key, built_in)
    values ('Administrator', 'administrator', 'administrator')
    on conflict do nothing;
insert into bh_grant (group_id, role_id, installation)
    select bh_user_group.id, bh_role.id, true
        from bh_user_group, bh_role
        where bh_user_group.built_in = 'administrators' and bh_role.built_in = 'administrator'
    on conflict do nothing;

-- The role that stood at the user is now the membership in a group.
do $$
begin
    if exists (
        select 1 from information_schema.columns
        where table_schema = current_schema() and table_name = 'bh_user'
            and column_name = 'role'
    ) then
        insert into bh_group_member (user_id, group_id)
            select bh_user.id, bh_user_group.id
                from bh_user, bh_user_group
                where bh_user.role = 'administrator'
                    and bh_user_group.built_in = 'administrators'
            on conflict do nothing;
        alter table bh_user drop column role;
    end if;
end
$$;
