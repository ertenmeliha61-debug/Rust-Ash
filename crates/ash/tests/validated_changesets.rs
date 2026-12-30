//! Warnings about changesets that are changed after they were validated. A test binary of its own,
//! because the logger belongs to the whole process.

use ash::config::{self, LogLevel};
use ash::prelude::*;
use std::sync::{Arc, Mutex};

domain! {
    pub ValidatedDomain;
    resources { resource ValidatedPost }
}
resource! {
    pub ValidatedPost, domain: ValidatedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :create { accept [:title]  argument :note, :string }
    }
}

#[test]
fn changes_after_the_validation_are_warned_about() {
    let messages = Arc::new(Mutex::new(vec![]));
    let logged = messages.clone();
    config::update(|config| {
        config.logger = Arc::new(move |level, message| {
            if level == LogLevel::Warn {
                logged.lock().unwrap().push(message.to_owned());
            }
        });
    });
    let warnings = || std::mem::take(&mut *messages.lock().unwrap());

    let early = Changeset::new(ValidatedPost).change_attribute("title", "a");
    let early = early.set_argument("note", "b");
    let changeset = Changeset::for_create(early, "create", (), ());
    assert!(changeset.valid, "{:?}", changeset.errors);
    assert_eq!(warnings(), [""; 0]);

    let changeset = changeset.force_change_attribute("title", "c").force_set_argument("note", "d");
    assert_eq!(warnings(), [""; 0]);

    let changeset = changeset.change_attribute("title", "e").set_argument("note", "f");
    let changeset = changeset.delete_argument("note");
    let seen = warnings();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert!(seen.iter().all(|m| m.contains("has already been validated for action :create")));
    assert!(seen[0].contains("you can use `force_change_attribute`"), "{}", seen[0]);
    assert!(seen[1].contains("you can use `force_set_argument`"), "{}", seen[1]);
    assert!(seen[2].contains("we prevent any changes using `delete_argument`"), "{}", seen[2]);

    // The change is made anyway.
    let post = ash::create(changeset, ()).unwrap();
    assert_eq!(post.value("title"), Value::from("e"));
    assert_eq!(warnings(), [""; 0]);
}
