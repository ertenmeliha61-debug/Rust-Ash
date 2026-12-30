//! Migrations: SQL files that make the tables of a database what the resources need.
//!
//! [`Codegen`] compares the resources with snapshots of the last time, and writes the difference as
//! files, which somebody reviews.

mod codegen;
mod definition;
mod files;
mod literal;
mod plan;
mod renames;
mod snapshot;

pub use codegen::{Changes, Codegen};

pub(crate) use definition::{VerifyReferences, migrate_option, references_option};
