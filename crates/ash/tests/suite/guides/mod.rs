//! The examples of the guides: what they show has to work as written, in the syntax of the macros.

mod action_rules;
mod actions;
mod actors;
mod aggregates;
mod atomics;
mod attributes;
mod authorizing;
mod calculations;
mod changes;
mod changeset_functions;
mod code_interfaces;
mod combinations;
mod concurrent_writes;
mod domains;
mod dsls;
mod embedded;
mod encryption;
mod error_handling;
mod expressions;
mod generators;
mod generic_actions;
mod get_started;
mod main_functions;
mod managing_relationships;
mod manual_actions;
mod monitoring;
mod multi_step_actions;
mod multitenancy;
mod notifiers;
mod pagination;
mod policies;
mod polymorphic;
mod preparations;
mod queries;
mod query_functions;
mod reactors;
mod reading;
mod relationships;
mod sensitive_data;
mod signals;
mod temporal_resources;
mod testing;
mod validations;
mod writing;

use ash::prelude::*;

domain! {
    pub Guides;
    resources { allow_unregistered? true }
}

/// The attributes of the examples are private, so no action accepts them.
fn create<T: ResourceModule>(_: T, input: Map) -> Record {
    ash::seed::seed(T::resource(), input, ()).unwrap()
}
/// A field of everything that a query returns, in order.
fn read(query: impl Into<Query>, field: &str) -> Vec<Value> {
    ash::read(query, ()).unwrap().iter().map(|record| record.value(field)).collect()
}
/// Like [`read`], but sorted.
fn read_sorted(query: impl Into<Query>, field: &str) -> Vec<Value> {
    let mut values = read(query, field);
    values.sort();
    values
}
fn texts<const N: usize>(texts: [&str; N]) -> Vec<Value> {
    texts.map(Value::from).to_vec()
}
/// The only record of a resource, with something loaded.
fn only<T: ResourceModule>(resource: T, load: impl Into<LoadStatement>) -> Record {
    let _ = resource;
    ash::read_one(Query::new(T::resource()).load(load), ()).unwrap().expect("there is a record")
}
