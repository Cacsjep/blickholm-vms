//! The sites of the installation.

use bh_model::error::ModelError;
use bh_model::id::SiteId;
use bh_model::name::DisplayName;
use bh_model::site::Site;
use tokio_postgres::Row;

use crate::connect::{Db, maybe_text, text};
use crate::error::DbError;

const ALL: &str = "select id::text, name, parent_id::text from bh_site
    order by name, id limit 10000";

impl Db {
    /// Ordered by name, at most 10,000. There is always at least one.
    pub async fn sites(&self) -> Result<Vec<Site>, DbError> {
        let rows = self.rows(ALL, &[]).await?;
        rows.iter().map(read).collect()
    }
}

fn read(row: &Row) -> Result<Site, DbError> {
    checked(text(row, 0)?, text(row, 1)?, maybe_text(row, 2)?)
}

fn checked(id: &str, name: &str, parent: Option<&str>) -> Result<Site, DbError> {
    let bad = |error: ModelError| DbError::bad_value("the site", id, &error.to_string());
    Ok(Site {
        id: SiteId::parse(id).map_err(bad)?,
        name: DisplayName::parse(name).map_err(bad)?,
        parent: parent.map(SiteId::parse).transpose().map_err(bad)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const ABOVE: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

    #[test]
    fn a_row_becomes_a_site() {
        let site = checked(ID, "Main site", Some(ABOVE)).unwrap();
        assert_eq!(site.id.as_str(), ID);
        assert_eq!(site.name.as_str(), "Main site");
        assert_eq!(site.parent, Some(SiteId::parse(ABOVE).unwrap()));
        assert_eq!(checked(ID, "Main site", None).unwrap().parent, None);
    }

    #[test]
    fn a_value_the_model_refuses_is_an_error_that_names_the_row() {
        for (name, parent) in [("", None), ("Main site", Some("7"))] {
            let error = checked(ID, name, parent).unwrap_err();
            assert!(matches!(error, DbError::BadValue { .. }), "{error}");
            assert!(error.to_string().contains(ID), "{error}");
        }
    }
}
