//! The database for reports, which only knows SQL. It needs `SHOP_WAREHOUSE_URL`, and the tables of `sql/schema.sql`.

use ash::prelude::*;
use postgres::{Client, NoTls};

pub fn connect() -> Result<Client> {
    let Ok(url) = std::env::var("SHOP_WAREHOUSE_URL") else {
        return Err(AshError::framework(
            "there is no database for reports: set `SHOP_WAREHOUSE_URL`",
        ));
    };
    Client::connect(&url, NoTls).map_err(failed)
}
pub fn failed(error: postgres::Error) -> AshError {
    AshError::framework(format!("the database for reports: {error}"))
}
