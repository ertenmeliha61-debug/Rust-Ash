//! History, soft deletes, states, search, tables and switches for Ash resources.
//!
//! Every part is an extension or a function of its own, and works without the others:
//!
//! * [`States`]: a state that only certain actions change, in [`states`]
//! * [`Archive`]: deleted records can come back, in [`archive`]
//! * [`History`]: who changed what, and when, in [`history`]
//! * [`Search`]: search in texts, also in Korean, Japanese and Chinese, in [`search`]
//! * [`table`]: records as CSV and Excel files, and back
//! * [`switch`]: features that are only there for some

mod actor;
pub mod archive;
pub mod history;
mod names;
pub mod search;
pub mod states;
pub mod switch;
pub mod table;

pub use archive::Archive;
pub use history::History;
pub use search::{Search, search_by};
pub use states::{States, transition_to};
pub use switch::switch_on;

/// Compiles the examples of the guide.
#[cfg(all(doctest, feature = "postgres"))]
#[doc = include_str!("../../../docs/data.md")]
struct Guide;
