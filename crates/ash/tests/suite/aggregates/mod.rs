//! Tests for aggregates: of queries, and of related and unrelated records.

mod authorization;
mod bypass;
mod posts;
mod tenants;
mod unrelated;

use ash::expr::RefField;
use ash::prelude::*;
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;

fn trusted() -> Opts {
    opts! { authorize: false }
}
fn create(resource: Resource, input: Map) -> Record {
    ash::create_input(resource, input, trusted()).unwrap()
}
fn of_field(field: &str) -> AggregateOpts {
    AggregateOpts { field: Some(RefField::Name(Atom::new(field))), ..Default::default() }
}
/// A single aggregate of a query.
fn aggregate(
    query: Query,
    kind: AggregateKind,
    options: AggregateOpts,
    opts: Opts,
) -> Result<Value> {
    let name = atom!("value");
    let mut values = ash::aggregate(query, vec![(name, kind, options)], opts)?;
    Ok(values.remove_name(name).expect("a value for the aggregate"))
}
/// An aggregate that was added to a query.
fn aggregated(record: &Record, name: &str) -> Value {
    record.aggregates.get_name(name).cloned().expect("the aggregate was loaded")
}
