//! Migrations: SQL files that make the tables of a database what the resources need.
//!
//! [`Codegen`] compares the resources with snapshots of the last time, and writes the difference as
//! files, which somebody reviews. [`Migrator`] runs them. `cargo ash codegen`, `cargo ash migrate`
//! and `cargo ash rollback` do both on the command line. See `docs/migrations.md`.

mod codegen;
mod definition;
mod files;
mod literal;
mod migrator;
mod plan;
mod renames;
mod snapshot;
mod tasks;

pub use codegen::{Changes, Codegen};
pub use migrator::{MigrationState, MigrationStatus, Migrator, Rollback};

pub(crate) use definition::{VerifyReferences, migrate_option, references_option};
pub(crate) use tasks::Tasks;
