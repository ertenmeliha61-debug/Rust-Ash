//! Tables: records as CSV and Excel files, and rows of such files as records.
//!
//! ```
//! use ash::prelude::*;
//! use ash_data::table::{self, Format};
//!
//! # resource! {
//! #     pub Product, domain: Shop, data_layer: Ets;
//! #     attributes {
//! #         uuid_primary_key :id
//! #         attribute :name, :string, public?: true, allow_nil?: false, labels: [ko: "상품명", en: "Name"]
//! #         attribute :price, :decimal, public?: true, labels: [ko: "가격", en: "Price"]
//! #     }
//! #     actions { defaults [:read, create: :*] }
//! # }
//! # domain! { pub Shop; resources { resource Product } }
//! # fn main() -> ash::Result<()> {
//! let file = "상품명,가격\nTea,4.50\nMilk,cheap\n";
//! let report = table::import(Product, "create", file.as_bytes(), Format::Csv, ())?;
//! // Nothing is created while something is wrong.
//! assert_eq!(report.created, 0);
//! assert_eq!((report.problems[0].row, report.problems[0].column.as_deref()), (3, Some("가격")));
//!
//! let report = table::import(Product, "create", "name,price\nTea,4.50\n".as_bytes(), Format::Csv, ())?;
//! assert_eq!(report.created, 1);
//!
//! let mut file = vec![];
//! table::Export::new(Product).fields(["name", "price"]).language("en").write(Format::Csv, &mut file)?;
//! assert_eq!(String::from_utf8(file).unwrap(), "\u{feff}Name,Price\nTea,4.50\n");
//! # Ok(())
//! # }
//! ```

mod cell;
mod export;
mod import;

pub use export::{Export, export};
pub use import::{Import, Problem, Report, import};

use ash::AshError;
use jiff::tz::TimeZone;

/// The kind of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Texts with commas in between, in UTF-8.
    Csv,
    /// Excel, since 2007.
    Xlsx,
}
impl Format {
    /// By the end of a name, such as `prices.xlsx`.
    pub fn of_file(name: &str) -> Option<Format> {
        match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
            "csv" => Some(Format::Csv),
            "xlsx" => Some(Format::Xlsx),
            _ => None,
        }
    }
    /// For the header `Content-Type` of a download.
    pub fn content_type(self) -> &'static str {
        match self {
            Format::Csv => "text/csv; charset=utf-8",
            Format::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        }
    }
}

fn timezone(name: &str) -> ash::Result<TimeZone> {
    TimeZone::get(name).map_err(|_| {
        AshError::framework(format!("there is no timezone `{name}`. They look like `Asia/Seoul`"))
    })
}
