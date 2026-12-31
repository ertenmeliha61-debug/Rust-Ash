//! The database for reports, which only knows SQL. It needs `SHOP_WAREHOUSE_URL`, and the tables of `sql/schema.sql`.

use ash::prelude::*;
use ash_postgres::Repo;
use std::env::var;

/// Connects before the first report is asked for. Without a database, all the rest of the shop works.
pub fn start() -> Result<()> {
    if let Ok(url) = var("SHOP_WAREHOUSE_URL") {
        Repo::connect(&url)?.start_as("warehouse");
    }
    Ok(())
}
/// Says what is missing, since Ash does not know the variable.
pub fn check() -> Result<()> {
    if var("SHOP_WAREHOUSE_URL").is_err() {
        return Err(AshError::framework(
            "there is no database for reports: set `SHOP_WAREHOUSE_URL`",
        ));
    }
    Ok(())
}
