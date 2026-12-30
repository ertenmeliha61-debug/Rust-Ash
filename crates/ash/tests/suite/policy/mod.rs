//! Policies.

mod always;
mod can_read;
mod conditions;
mod creates;
mod dependencies;
mod domain;
mod evaluation;
mod keysets;
mod leaks;
mod manual_checks;
mod matrix;
mod random;
mod reports;
mod roles;
mod runtime;
mod simple;
mod social;
mod solving;

use ash::prelude::*;

/// Creates a record without asking any policy.
fn seed(resource: impl Into<Resource>, input: Map) -> Record {
    ash::create_input(resource, input, opts! { authorize: false }).unwrap()
}
fn ids(records: impl IntoIterator<Item = Record>) -> Vec<Value> {
    let mut ids: Vec<Value> = records.into_iter().map(|record| record.value("id")).collect();
    ids.sort();
    ids
}
fn sorted_ids(records: &[&Record]) -> Vec<Value> {
    ids(records.iter().copied().cloned())
}
#[track_caller]
fn assert_forbidden<T: std::fmt::Debug>(result: Result<T>) -> AshError {
    let error = result.unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
    error
}
