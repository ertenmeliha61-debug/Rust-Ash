//! Identities that are checked with a read: early, for a form, or before the record is written.

use crate::support::{assert_error, stored};
use ash::prelude::*;

domain! {
    pub TestDomain, name: "IdentitiesTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}
resource! {
    pub Post, name: "IdentitiesTest.Post", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :url, :string, public?: true
        attribute :uniq_nil, :string, public?: true
    }
    identities {
        identity :unique_title, [:title], eager_check_with: TestDomain, field_names: [:title, :slug]
        identity :unique_url, [:url], pre_check_with: TestDomain
        identity :unique_uniq_nil, [:uniq_nil], eager_check_with: TestDomain, nils_distinct?: false
    }
}

fn new(input: Map) -> Changeset {
    Changeset::for_create(Post, "create", input, ())
}
/// The fields of the only error, which must say that the value is taken.
#[track_caller]
fn taken(changeset: &Changeset) -> Value {
    assert!(!changeset.valid);
    let [error] = &changeset.errors[..] else { panic!("{:?}", changeset.errors) };
    assert_eq!(error.kind(), ErrorKind::InvalidChanges);
    assert_eq!(error.get_message(), Some("has already been taken"));
    error.get("fields").cloned().unwrap()
}

#[test]
fn eager_checks_run_while_the_changeset_is_built() {
    ash::create(new(map! { title: "fred", uniq_nil: "foo" }), ()).unwrap();
    // The name of the identity's fields can be different.
    assert_eq!(taken(&new(map! { title: "fred" })), list![atom!("title"), atom!("slug")]);
    assert!(new(map! { title: "george" }).valid);
}

#[test]
fn nil_can_be_a_value_like_others() {
    ash::create(new(map! { title: "a" }), ()).unwrap();
    assert_eq!(taken(&new(map! { title: "fred" })), list![atom!("uniq_nil")]);
    assert!(new(map! { title: "fred", uniq_nil: "foo" }).valid);
}

#[test]
fn pre_checks_run_before_the_record_is_written() {
    let input = |title: &str| map! { title: title, url: "example.com", uniq_nil: title };
    ash::create(new(input("fred")), ()).unwrap();
    let changeset = new(input("george"));
    assert!(changeset.valid);
    let error = assert_error(ash::create(changeset, ()), "url: has already been taken");
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert_eq!(stored(Post::resource()).len(), 1);
}
