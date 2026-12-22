//! The places an installation is made of. A site may lie under another one.

use serde::{Deserialize, Serialize};

use crate::id::SiteId;
use crate::name::DisplayName;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub id: SiteId,
    pub name: DisplayName,
    pub parent: Option<SiteId>,
}

/// The site itself, the one above it and so on up to the top: every place whose grants reach
/// what lies in `id`. It ends at a site that is not in the list, and where the parents run in a
/// circle. A site that is not in the list has an empty line.
pub fn line(sites: &[Site], id: &SiteId) -> Vec<SiteId> {
    let mut line: Vec<SiteId> = Vec::new();
    let mut next = Some(id);
    while let Some(site) = next.and_then(|id| sites.iter().find(|site| site.id == *id)) {
        if line.contains(&site.id) {
            break;
        }
        line.push(site.id.clone());
        next = site.parent.as_ref();
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(number: u8) -> SiteId {
        SiteId::parse(&format!("00000000-0000-4000-8000-0000000000{number:02}")).unwrap()
    }

    fn site(number: u8, parent: Option<u8>) -> Site {
        Site {
            id: id(number),
            name: DisplayName::parse("Main site").unwrap(),
            parent: parent.map(id),
        }
    }

    #[test]
    fn a_line_goes_from_the_site_to_the_top() {
        let sites = [
            site(1, None),
            site(2, Some(1)),
            site(3, Some(2)),
            site(4, None),
        ];
        assert_eq!(line(&sites, &id(3)), [id(3), id(2), id(1)]);
        assert_eq!(line(&sites, &id(1)), [id(1)]);
        assert!(line(&sites, &id(9)).is_empty());
    }

    #[test]
    fn a_line_ends_when_the_stored_parents_are_broken() {
        let circle = [site(1, Some(2)), site(2, Some(1))];
        assert_eq!(line(&circle, &id(1)), [id(1), id(2)]);
        let lost = [site(1, Some(9))];
        assert_eq!(line(&lost, &id(1)), [id(1)]);
    }

    #[test]
    fn a_site_goes_through_json() {
        let json = serde_json::to_string(&site(1, None)).unwrap();
        assert_eq!(
            json,
            r#"{"id":"00000000-0000-4000-8000-000000000001","name":"Main site","parent":null}"#
        );
        assert_eq!(serde_json::from_str::<Site>(&json).unwrap(), site(1, None));
    }
}
