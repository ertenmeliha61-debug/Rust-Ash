//! The scalar types, and arrays of them.

mod api;
mod crypto;
mod dates;
mod durations;
mod numbers;
mod ranges;
mod resources;
mod strings;

use ash::error::TypeError;
use ash::types::{self, TypeResult};
use ash::value::iso8601;
use ash::{Keyword, TypeRef, Value, kw, list};

/// Constraints as a definition gives them to the type.
fn init(type_: &str, constraints: Keyword) -> Keyword {
    types::init(&TypeRef::from(type_), constraints).unwrap()
}
fn init_error(type_: &str, constraints: Keyword) -> String {
    types::init(&TypeRef::from(type_), constraints).unwrap_err().message_text()
}
fn cast(type_: &str, value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_input(&TypeRef::from(type_), value.into(), constraints)
}
fn apply(type_: &str, value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::apply_constraints(&TypeRef::from(type_), value.into(), constraints)
}
fn dump(type_: &str, value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::dump_to_native(&TypeRef::from(type_), value.into(), constraints)
}
fn load(type_: &str, value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_stored(&TypeRef::from(type_), value.into(), constraints)
}
fn dump_embedded(type_: &str, value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::dump_to_embedded(&TypeRef::from(type_), value.into(), constraints)
}
fn load_embedded(type_: &str, value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_from_embedded(&TypeRef::from(type_), value.into(), constraints)
}
fn coerce(type_: &str, value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::coerce(&TypeRef::from(type_), value.into(), constraints)
}
/// The messages of an error with their variables filled in.
fn messages(result: TypeResult) -> Vec<String> {
    let TypeError::Details(details) = result.unwrap_err() else { panic!("expected details") };
    details
        .into_iter()
        .map(|detail| {
            detail.vars.iter().fold(detail.message, |message, (name, value)| {
                message.replace(&format!("%{{{name}}}"), &value.to_string())
            })
        })
        .collect()
}
fn generate(type_: &TypeRef, constraints: &Keyword, count: usize) -> Vec<Value> {
    use rand::SeedableRng;
    let generator = types::generator(type_, constraints).unwrap();
    let mut rng = rand::rngs::StdRng::seed_from_u64(42);
    (0..count).map(|_| generator.generate(&mut rng)).collect()
}

fn date(text: &str) -> Value {
    iso8601::parse_date(text).unwrap().into()
}
fn utc(text: &str) -> Value {
    iso8601::parse_datetime(text).unwrap().into()
}
fn naive(text: &str) -> Value {
    iso8601::parse_naive_datetime(text).unwrap().into()
}
fn duration(text: &str) -> Value {
    ash::value::Duration::from_iso8601(text).unwrap().into()
}
fn decimal(text: &str) -> Value {
    ash::value::decimal::parse(text).unwrap().into()
}
