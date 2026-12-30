//! When a version of a temporal resource was written, next to the time it applies to.

use super::{TemporalDomain, utc};
use ash::prelude::*;
use ash::types::TypeRef;
use chrono::{DateTime, Utc};

resource! {
    pub TemporalRecorded, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    temporal { recorded_at :recorded_at }
    actions {
        defaults [:read, :destroy, create: [:id, :name]]
        update :update { primary? true  accept [:name] }
        update :update_atomic { accept [:name]  require_atomic? true }
        update :update_in_memory { accept [:name]  require_atomic? false  atomic_upgrade? false }
        update :stamp {
            accept []
            change set_attribute(:touched_at, Value::now)
            change set_attribute(:recorded_at, Value::now)
        }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :touched_at, :utc_datetime_usec
        create_timestamp :inserted_at
        update_timestamp :updated_at
    }
}
resource! {
    pub TemporalDeclared, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    temporal { recorded_at :written_at }
    actions { defaults [:read, create: [:id]] }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        create_timestamp :inserted_at
        create_timestamp :written_at, public?: true
    }
}

fn past() -> DateTime<Utc> {
    utc("2020-06-15T12:00:00.000000Z")
}
fn later() -> DateTime<Utc> {
    utc("2021-06-15T12:00:00.000000Z")
}
fn create(opts: Opts) -> Record {
    ash::create_input(TemporalRecorded, map! { id: 1, name: "a" }, opts).unwrap()
}
fn start(record: &Record) -> Value {
    let Value::Range(period) = &record["valid_at"] else { panic!("{record:?}") };
    period.lower.clone().unwrap()
}

#[test]
fn the_attribute_is_added() {
    let resource = TemporalRecorded::resource();
    let attribute = resource.attribute("recorded_at").unwrap();
    assert_eq!(attribute.type_, TypeRef::from("utc_datetime_usec"));
    assert!(!attribute.public && !attribute.writable && !attribute.allow_nil);
    assert_eq!(resource.temporal_recorded_at(), Some(atom!("recorded_at")));
    assert_eq!(super::versioned().temporal_recorded_at(), None);
}

#[test]
fn a_write_that_is_made_now_has_one_instant() {
    let record = create(opts! {});
    assert_eq!(record["recorded_at"], start(&record));
    assert_eq!(record["inserted_at"], start(&record));
}

#[test]
fn only_this_attribute_is_the_actual_time() {
    let before = Value::now();
    let created = create(opts! { as_of: past() });
    for name in ["inserted_at", "updated_at"] {
        assert_eq!(created[name], past().into(), "{name}");
    }
    assert_eq!(start(&created), past().into());
    assert!(created["recorded_at"] >= before);

    for action in ["update", "update_atomic", "update_in_memory"] {
        ash::data_layer::ets::Ets::stop(TemporalRecorded::resource()).unwrap();
        let created = create(opts! { as_of: past() });
        let before = Value::now();
        let input = map! { name: "b" };
        let changeset = Changeset::for_update(&created, action, input, opts! { as_of: later() });
        let updated = ash::update(changeset, ()).unwrap();
        assert_eq!(updated["updated_at"], later().into(), "{action}");
        assert!(updated["recorded_at"] >= before, "{action}");
        // The version that ended is as it was.
        let versions = ash::read(TemporalRecorded, opts! { as_of: past() }).unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0]["name"], "a".into());
        assert_eq!(versions[0]["recorded_at"], created["recorded_at"], "{action}");
    }
}

#[test]
fn changes_that_set_the_current_time() {
    let created = create(opts! { as_of: past() });
    let before = Value::now();
    let changeset = Changeset::for_update(&created, "stamp", (), opts! { as_of: later() });
    let updated = ash::update(changeset, ()).unwrap();
    assert_eq!(updated["touched_at"], later().into());
    assert!(updated["recorded_at"] >= before);
}

#[test]
fn a_declared_attribute_is_kept() {
    assert!(TemporalDeclared::resource().attribute("written_at").unwrap().public);
    let before = Value::now();
    let record = ash::create_input(TemporalDeclared, map! { id: 1 }, opts! { as_of: past() });
    let record = record.unwrap();
    assert_eq!(record["inserted_at"], past().into());
    assert!(record["written_at"] >= before);
}
