//! `documentation/topics/security/policies.md`

mod checks;
mod creates;
mod decisions;
mod errors;
mod fields;
mod related;

use super::*;
use ash::policy::*;
use ash::resource::AuthorizeWith;

resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true  transaction_group :guides_policies }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :super_user, :boolean, default: false
        attribute :active, :boolean, default: true
        attribute :role, :atom
    }
}

fn user(input: Map) -> Record {
    create(User, input)
}
#[track_caller]
fn assert_forbidden<T: std::fmt::Debug>(result: Result<T>) -> AshError {
    let error = result.unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
    error
}
#[track_caller]
fn assert_not_found<T: std::fmt::Debug>(result: Result<T>) {
    let error = result.unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
}
/// Everything the actor can read, by a field.
fn visible(query: impl Into<Query>, field: &str, actor: impl Into<Value>) -> Vec<Value> {
    let records = ash::read(query, opts! { actor: actor }).unwrap();
    let mut values: Vec<Value> = records.iter().map(|record| record.value(field)).collect();
    values.sort();
    values
}
