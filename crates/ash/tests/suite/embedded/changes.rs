use super::*;
use ash::{ErrorKind, atom, map};

fn ketchum() -> Map {
    map! { first_name: "ash", last_name: "ketchum" }
}
fn messages(errors: &[AshError]) -> Vec<String> {
    errors.iter().map(AshError::message_text).collect()
}

#[test]
fn existing_values_are_updated() {
    let author = create(*AUTHOR, map! { profile: ketchum() }).unwrap();
    let error = errors(update(&author, map! { profile: map!{ counter: -1 } }));
    assert_eq!(error[0].get_field(), Some(atom!("counter")));
    assert_eq!(error[0].get_message(), Some("must be increasing"));
    assert_eq!(error[0].path(), path(&["profile"]));

    let author = update(&author, map! { profile: map!{ counter: 1 } }).unwrap();
    assert_eq!(author["profile"].field("counter"), 1.into());
    assert_eq!(author["profile"].field("first_name"), "ash".into());
}

#[test]
fn removed_values_are_destroyed() {
    let author = create(*AUTHOR, map! { profile: ketchum() }).unwrap();
    let error = errors(update(&author, map! { profile: () }));
    assert!(messages(&error)[0].contains("must be named \"destroy me\" to remove a profile"));

    let name = map! { first_name: "destroy", last_name: "me" };
    let author = update(&author, map! { profile: name }).unwrap();
    let author = update(&author, map! { profile: () }).unwrap();
    assert_eq!(author["profile"], Value::Nil);
}

#[test]
fn values_with_another_primary_key_replace_the_existing_one() {
    let author = create(*AUTHOR, map! { profile_with_id: ketchum() }).unwrap();
    let other = map! { first_name: "foo", last_name: "bar" };
    let error = errors(update(&author, map! { profile_with_id: other.clone() }));
    assert!(messages(&error)[0].contains("must be named \"destroy me\" to remove a profile"));

    let id = author["profile_with_id"].field("id");
    let same = map! { ("id"): id.clone(), first_name: "destroy", last_name: "me" };
    let author = update(&author, map! { profile_with_id: same }).unwrap();
    assert_eq!(author["profile_with_id"].field("id"), id);
    assert_eq!(author["profile_with_id"].field("first_name"), "destroy".into());

    let author = update(&author, map! { profile_with_id: other }).unwrap();
    assert_ne!(author["profile_with_id"].field("id"), id);
    assert_eq!(author["profile_with_id"].field("first_name"), "foo".into());
}

#[test]
fn values_can_be_replaced_instead_of_updated() {
    let replaced = Attribute {
        constraints: kw! { on_update: atom!("replace") },
        ..public("profile", *PROFILE)
    };
    let author = parent("Replacing", vec![replaced]);
    let author = create(author, map! { profile: ketchum() }).unwrap();
    let error = errors(update(&author, map! { profile: map!{ first_name: "foo" } }));
    assert_eq!(error[0].get_message(), Some("must be present"));
    let input = map! { first_name: "foo", last_name: "bar" };
    let author = update(&author, map! { profile: input }).unwrap();
    assert_eq!(author["profile"].field("last_name"), "bar".into());
}

#[test]
fn equal_values_are_not_a_change() {
    let author = create(*AUTHOR, map! { profile: ketchum() }).unwrap();
    let changes = |profile: Value| {
        let changeset = Changeset::for_update(&author, "update", map! { profile: profile }, ());
        assert!(changeset.valid, "{:?}", changeset.errors);
        changeset.changing_attribute("profile")
    };
    assert!(!changes(author["profile"].clone()));
    assert!(!changes(ketchum().into()));
    assert!(!changes(map! { ("first_name"): "ash", ("last_name"): "ketchum" }.into()));
    assert!(changes(map! { first_name: "gary", last_name: "oak" }.into()));

    let same = map! { ("first_name"): "ash", ("last_name"): "ketchum", ("counter"): 0 };
    let changeset = Changeset::for_update(&author, "update", map! { profile: same }, ());
    assert!(!changeset.changing_attributes() && changeset.attributes.is_empty());
}

/// What notifiers are told.
#[test]
fn the_context_says_whether_something_has_changed() {
    let author = create(*AUTHOR, map! { profile: ketchum() }).unwrap();
    let changed = |author: &Record, profile: Map| {
        let changeset = Changeset::for_update(author, "update", map! { profile: profile }, ());
        let opts = ash::opts! { return_notifications: true };
        let (author, notifications) = ash::update_returning_notifications(changeset, opts).unwrap();
        let changeset = notifications[0].changeset.as_ref().unwrap();
        (author, changeset.context.get_atom("changed?").cloned())
    };
    assert_eq!(changed(&author, ketchum()).1, Some(false.into()));
    let oak = map! { first_name: "gary", last_name: "oak" };
    let (author, flag) = changed(&author, oak);
    assert_eq!(flag, Some(true.into()));
    let same = map! { ("first_name"): "gary", ("last_name"): "oak" };
    assert_eq!(changed(&author, same).1, Some(false.into()));
}

#[test]
fn unknown_update_input_is_an_error() {
    let author = create(*AUTHOR, map! { profile: ketchum() }).unwrap();
    let error = errors(update(&author, map! { profile: map!{ nope: 1 } }));
    assert_eq!(error[0].kind(), ErrorKind::NoSuchInput);
    assert_eq!(error[0].path(), path(&["profile"]));
}
