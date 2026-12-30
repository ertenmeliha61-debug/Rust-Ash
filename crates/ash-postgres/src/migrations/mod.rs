//! Migrations: SQL files that make the tables of a database what the resources need.
//!
//! [`Codegen`] compares the resources with snapshots of the last time, and writes the difference as
//! files, which somebody reviews. [`Migrator`] runs them.

mod codegen;
mod definition;
mod files;
mod literal;
mod migrator;
mod plan;
mod renames;
mod snapshot;

pub use codegen::{Changes, Codegen};
pub use migrator::{MigrationState, MigrationStatus, Migrator, Rollback};

pub(crate) use definition::{VerifyReferences, migrate_option, references_option};
