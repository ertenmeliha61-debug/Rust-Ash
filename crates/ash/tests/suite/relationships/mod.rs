//! Tests for loading relationships of all kinds, on queries and on records.

mod definitions;
mod field_policies;
mod in_memory;
mod join_records;
mod manual;
mod pages;
mod parallel;
mod posts;
mod random;
mod through;
mod through_values;

use ash::changeset::{ManageOpts, ManageType};
use ash::prelude::*;

fn create(resource: Resource, input: Map) -> Record {
    ash::create_input(resource, input, opts! { authorize: false }).unwrap()
}
/// Creates a record that is related to others with `append_and_remove`.
fn create_related(resource: Resource, input: Map, name: &str, related: impl Into<Value>) -> Record {
    let opts = opts! { authorize: false };
    let changeset = Changeset::for_create(resource, "create", input, opts.clone())
        .manage_relationship(name, related, ManageOpts::of_type(ManageType::AppendAndRemove));
    ash::create(changeset, opts).unwrap()
}
fn read(query: Query) -> Vec<Record> {
    ash::read(query, ()).unwrap().into_records()
}
fn load(record: &Record, load: impl Into<LoadStatement>) -> Record {
    ash::load(record.clone(), load, ()).unwrap()
}
fn lazily(record: &Record, load: impl Into<LoadStatement>) -> Record {
    ash::load(record.clone(), load, opts! { lazy: true }).unwrap()
}
/// The values of a field of all records, in order.
fn values<'a>(records: impl IntoIterator<Item = &'a Record>, field: &str) -> Value {
    records.into_iter().map(|record| record.value(field)).collect()
}
/// The values of a field of related records, sorted.
fn related(record: &Record, relationship: &str, field: &str) -> Value {
    let related = record.related_list(relationship);
    let mut values: Vec<Value> = related.iter().map(|record| record.value(field)).collect();
    values.sort();
    values.into()
}
