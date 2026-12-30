//! Helpers shared by tests.

use ash::SubjectRef;
use ash::policy::{PolicyState, SimpleCheck};
use ash::prelude::*;
use ash::resource::change::AtomicValidation;
use ash::resource::validation::Validation;
use ash::types::Atomic;

/// Everything that is stored for a resource, straight from the data layer. With `private? true`
/// that is what the current test wrote.
pub fn stored(resource: Resource) -> Vec<Record> {
    let data_layer = resource.data_layer();
    let query = data_layer.resource_to_query(resource, resource.domain());
    data_layer.run_query(query, resource).map_err(|e| e.error).expect("the read works")
}
/// The id of a record.
pub fn id(record: &Record) -> Value {
    record.value("id")
}
/// The values of a field of everything that is stored, sorted.
pub fn stored_values(resource: Resource, field: &str) -> Vec<Value> {
    let mut values: Vec<Value> = stored(resource).iter().map(|r| r.value(field)).collect();
    values.sort();
    values
}
/// Removes everything that is stored for a resource, straight from the data layer.
pub fn clear(resource: Resource) {
    for record in stored(resource) {
        ash::data_layer::destroy(resource, &Changeset::new(record))
            .map_err(|e| e.error)
            .expect("the destroy works");
    }
}
/// Fails unless the action failed with an error that contains the text.
#[track_caller]
pub fn assert_error<T: std::fmt::Debug>(result: ash::Result<T>, text: &str) -> AshError {
    let error = result.expect_err("the action must fail");
    let message = error.to_string();
    assert!(message.contains(text), "expected {text:?} in: {message}");
    error
}

/// Keeps the Mnesia store running, with tables for the resources, while a test uses it. There is one
/// store for the whole program, which other tests restart.
pub fn start_mnesia(resources: &[Resource]) -> impl Drop + use<> {
    let guard = crate::mnesia_data_layer::STORE.read();
    ash::data_layer::mnesia::Mnesia::start(None, resources).unwrap();
    guard
}

thread_local! {
    static SEEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
}
/// Remembers that something happened, for [`seen`]. Works in the thread of the test only.
pub fn see(what: impl Into<String>) {
    SEEN.with_borrow_mut(|seen| seen.push(what.into()));
}
/// What happened since the last call, in order.
pub fn seen() -> Vec<String> {
    SEEN.take()
}

/// A validation that always passes, but only works atomically.
pub struct AtomicOnly;
impl Validation for AtomicOnly {
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        unreachable!()
    }
    fn has_validate(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: SubjectRef<'_>, _: &Context) -> ash::Result<Atomic<Vec<AtomicValidation>>> {
        Ok(Atomic::Atomic(vec![]))
    }
}
/// Whether `admin` is set for the actor, which can only be decided once the record is there.
pub struct AdminByRecord;
impl SimpleCheck for AdminByRecord {
    fn describe(&self) -> String {
        "the actor is an admin".into()
    }
    fn requires_original_data(&self, _: &PolicyState) -> bool {
        true
    }
    fn matches(&self, actor: &Value, _: &PolicyState) -> ash::Result<bool> {
        Ok(actor.field("admin").is_truthy())
    }
}
