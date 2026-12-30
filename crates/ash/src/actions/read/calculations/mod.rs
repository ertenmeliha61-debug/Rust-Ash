//! Calculations: what they depend on, where they run, and running them in memory.
//!
//! A calculation that needs something that the caller asked for in a different way, such as the same
//! relationship with another filter, gets its own copy of it. The copy is loaded as a calculation
//! or aggregate with a special name, see `dependencies`. Before the calculation runs, the copy is
//! moved to where it is expected (`rewrites`), and at the end of the read it is removed.

pub(super) mod dependencies;
pub(super) mod forbidden;
pub(super) mod requirements;
mod rewrites;
mod run;
mod standalone;

pub use dependencies::without_dependencies;
pub use requirements::merge_query_load;
pub use rewrites::{all_rewrites, rewrite};
pub use run::run;
pub use standalone::calculate;
