//! User groups, roles and grants, and what a user holds through their groups.

use bh_model::access::{BuiltInRole, Grant, Held, Role, Scope, UserGroup};
use bh_model::error::ModelError;
use bh_model::id::{GrantId, GroupId, RoleId, SiteId, UserId};
use bh_model::name::DisplayName;
use tokio_postgres::Row;

use crate::connect::{Db, maybe_text, text};
use crate::error::DbError;

const GROUPS: &str = "select id::text, name, built_in from bh_user_group
    order by name, id limit 10000";

const ROLES: &str = "select id::text, name, built_in from bh_role order by name, id limit 10000";

// A grant without a site is one on the whole installation: bh_grant_one_place sees to that.
const GRANTS: &str = "select id::text, group_id::text, role_id::text, site_id::text from bh_grant
    order by id limit 10000";

const HELD: &str = "select distinct bh_role.built_in, bh_grant.site_id::text
    from bh_group_member
        join bh_grant on bh_grant.group_id = bh_group_member.group_id
        join bh_role on bh_role.id = bh_grant.role_id
    where bh_group_member.user_id = $1::uuid
    limit 10000";

impl Db {
    /// Ordered by name, at most 10,000.
    pub async fn user_groups(&self) -> Result<Vec<UserGroup>, DbError> {
        let rows = self.rows(GROUPS, &[]).await?;
        rows.iter()
            .map(|row| group(text(row, 0)?, text(row, 1)?, maybe_text(row, 2)?))
            .collect()
    }

    /// Ordered by name, at most 10,000.
    pub async fn roles(&self) -> Result<Vec<Role>, DbError> {
        let rows = self.rows(ROLES, &[]).await?;
        rows.iter()
            .map(|row| role(text(row, 0)?, text(row, 1)?, text(row, 2)?))
            .collect()
    }

    /// At most 10,000.
    pub async fn grants(&self) -> Result<Vec<Grant>, DbError> {
        let rows = self.rows(GRANTS, &[]).await?;
        rows.iter().map(grant).collect()
    }

    /// What `bh_model::access::may` decides with: every grant of every group of this user. It
    /// is empty for a user who is in no group.
    pub async fn held_by(&self, user: &UserId) -> Result<Vec<Held>, DbError> {
        let rows = self.rows(HELD, &[user.as_str()]).await?;
        rows.iter()
            .map(|row| held(user, text(row, 0)?, maybe_text(row, 1)?))
            .collect()
    }
}

fn group(id: &str, name: &str, built_in: Option<&str>) -> Result<UserGroup, DbError> {
    let bad = |error: ModelError| DbError::bad_value("the user group", id, &error.to_string());
    Ok(UserGroup {
        id: GroupId::parse(id).map_err(bad)?,
        name: DisplayName::parse(name).map_err(bad)?,
        built_in: built_in.is_some(),
    })
}

fn role(id: &str, name: &str, built_in: &str) -> Result<Role, DbError> {
    let bad = |error: ModelError| DbError::bad_value("the role", id, &error.to_string());
    Ok(Role {
        id: RoleId::parse(id).map_err(bad)?,
        name: DisplayName::parse(name).map_err(bad)?,
        built_in: built_in_role("the role", id, built_in)?,
    })
}

fn grant(row: &Row) -> Result<Grant, DbError> {
    let id = text(row, 0)?;
    let bad = |error: ModelError| DbError::bad_value("the grant", id, &error.to_string());
    Ok(Grant {
        id: GrantId::parse(id).map_err(bad)?,
        group: GroupId::parse(text(row, 1)?).map_err(bad)?,
        role: RoleId::parse(text(row, 2)?).map_err(bad)?,
        scope: scope(maybe_text(row, 3)?).map_err(bad)?,
    })
}

fn held(user: &UserId, role: &str, site: Option<&str>) -> Result<Held, DbError> {
    let entry = "the grants of the user";
    Ok(Held {
        role: built_in_role(entry, user.as_str(), role)?,
        scope: scope(site)
            .map_err(|error| DbError::bad_value(entry, user.as_str(), &error.to_string()))?,
    })
}

fn scope(site: Option<&str>) -> Result<Scope, ModelError> {
    match site {
        Some(site) => SiteId::parse(site).map(Scope::Site),
        None => Ok(Scope::Installation),
    }
}

fn built_in_role(entry: &str, id: &str, text: &str) -> Result<BuiltInRole, DbError> {
    BuiltInRole::from_text(text).ok_or_else(|| {
        let start: String = text.chars().take(100).collect();
        let said = format!("{start:?} is not a built-in role: it must be administrator.");
        DbError::bad_value(entry, id, &said)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    #[test]
    fn valid_rows_become_groups_roles_and_grants() {
        let made = group(ID, "Administrators", Some("administrators")).unwrap();
        assert!(made.built_in);
        assert!(!group(ID, "Night shift", None).unwrap().built_in);
        let made = role(ID, "Administrator", "administrator").unwrap();
        assert_eq!(made.built_in, BuiltInRole::Administrator);
        let user = UserId::parse(ID).unwrap();
        let everywhere = held(&user, "administrator", None).unwrap();
        assert_eq!(everywhere.scope, Scope::Installation);
        let there = held(&user, "administrator", Some(ID)).unwrap();
        assert_eq!(there.scope, Scope::Site(SiteId::parse(ID).unwrap()));
    }

    #[test]
    fn a_value_the_model_refuses_is_an_error_that_names_the_row() {
        let user = UserId::parse(ID).unwrap();
        let errors = [
            group(ID, "", None).unwrap_err(),
            role(ID, "", "administrator").unwrap_err(),
            role(ID, "King", "king").unwrap_err(),
            held(&user, "king", None).unwrap_err(),
            held(&user, "administrator", Some("7")).unwrap_err(),
        ];
        for error in errors {
            assert!(matches!(error, DbError::BadValue { .. }), "{error}");
            assert!(error.to_string().contains(ID), "{error}");
        }
    }
}
