//! Who may do what: a right is a verb, a role is a named set of them, and a grant says that a
//! user group has a role in one place and in everything below it. Grants add up, nothing is
//! ever denied, and rights go to groups only.

use serde::{Deserialize, Serialize};

use crate::id::{GrantId, GroupId, RoleId, SiteId};
use crate::name::DisplayName;

/// What a role can allow. A right is added together with the first thing that needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Right {
    /// The thing is in the tree and the search, with its state.
    See,
    /// Change settings, add and remove.
    Configure,
    /// Accept, refuse, restart and update servers.
    Operate,
    /// Users, groups, roles and grants.
    ManageAccess,
}

impl Right {
    /// Every right, in the order in which a page lists them.
    pub const ALL: [Self; 4] = [
        Self::See,
        Self::Configure,
        Self::Operate,
        Self::ManageAccess,
    ];
}

/// The roles the product brings. What they allow is decided here and not stored, so that a right
/// that is added later is in them at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltInRole {
    Administrator,
}

impl BuiltInRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Administrator => "administrator",
        }
    }

    pub fn from_text(text: &str) -> Option<Self> {
        [Self::Administrator]
            .into_iter()
            .find(|role| role.as_str() == text)
    }

    pub fn allows(self, _right: Right) -> bool {
        match self {
            Self::Administrator => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub id: RoleId,
    pub name: DisplayName,
    pub built_in: BuiltInRole,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserGroup {
    pub id: GroupId,
    pub name: DisplayName,
    /// The group of the administrators, which is there from the start.
    pub built_in: bool,
}

/// Where a grant holds, together with everything below.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Scope {
    Installation,
    Site(SiteId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub id: GrantId,
    pub group: GroupId,
    pub role: RoleId,
    pub scope: Scope,
}

/// What a user holds through one of their groups: all that is needed to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub role: BuiltInRole,
    pub scope: Scope,
}

/// Whether these grants allow `right` at a thing. `line` is the site of the thing and the sites
/// above it ([`crate::site::line`]). It is empty for what belongs to no site, such as a server
/// that waits to be accepted; only a grant on the whole installation reaches that.
pub fn may(held: &[Held], right: Right, line: &[SiteId]) -> bool {
    held.iter().any(|one| {
        let reaches = match &one.scope {
            Scope::Installation => true,
            Scope::Site(site) => line.contains(site),
        };
        reaches && one.role.allows(right)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(number: u8) -> SiteId {
        SiteId::parse(&format!("00000000-0000-4000-8000-0000000000{number:02}")).unwrap()
    }

    fn administrator(scope: Scope) -> Held {
        Held {
            role: BuiltInRole::Administrator,
            scope,
        }
    }

    #[test]
    fn all_holds_every_right_once() {
        // serde names every variant when it refuses one, so a new right cannot be forgotten.
        let refused = serde_json::from_str::<Right>("\"x\"").unwrap_err();
        let refused = refused.to_string();
        let named: Vec<&str> = refused.split('`').skip(3).step_by(2).collect();
        let all = Right::ALL.map(|right| serde_json::to_string(&right).unwrap());
        assert_eq!(all.each_ref().map(|name| name.trim_matches('"')), named[..]);
    }

    #[test]
    fn an_administrator_of_the_installation_may_do_everything_everywhere() {
        let held = [administrator(Scope::Installation)];
        for right in Right::ALL {
            assert!(may(&held, right, &[]), "{right:?}");
            assert!(may(&held, right, &[site(2), site(1)]), "{right:?}");
        }
    }

    #[test]
    fn a_grant_on_a_site_holds_there_and_below_only() {
        let held = [administrator(Scope::Site(site(2)))];
        assert!(may(&held, Right::Operate, &[site(2), site(1)]));
        assert!(may(&held, Right::Operate, &[site(3), site(2), site(1)]));
        assert!(!may(&held, Right::Operate, &[site(1)]), "the site above");
        assert!(!may(&held, Right::Operate, &[site(4), site(1)]), "beside");
        assert!(!may(&held, Right::Operate, &[]), "belongs to no site");
    }

    #[test]
    fn grants_add_up_and_without_one_nothing_is_allowed() {
        let both = [
            administrator(Scope::Site(site(2))),
            administrator(Scope::Site(site(3))),
        ];
        assert!(may(&both, Right::See, &[site(2)]));
        assert!(may(&both, Right::See, &[site(3)]));
        for right in Right::ALL {
            assert!(!may(&[], right, &[site(2)]), "{right:?}");
        }
    }

    #[test]
    fn a_role_goes_through_its_text() {
        let role = BuiltInRole::Administrator;
        assert_eq!(BuiltInRole::from_text(role.as_str()), Some(role));
        for bad in ["", "Administrator", "viewer"] {
            assert_eq!(BuiltInRole::from_text(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_scope_goes_through_json() {
        let json = serde_json::to_string(&Scope::Installation).unwrap();
        assert_eq!(json, r#"{"kind":"installation"}"#);
        let scope = Scope::Site(site(1));
        let json = serde_json::to_string(&scope).unwrap();
        assert_eq!(
            json,
            r#"{"kind":"site","id":"00000000-0000-4000-8000-000000000001"}"#
        );
        assert_eq!(serde_json::from_str::<Scope>(&json).unwrap(), scope);
    }
}
