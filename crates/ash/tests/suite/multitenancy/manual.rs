//! Records from manual actions and from hooks know their tenant too.

use super::*;
use ash::BulkStatus;
use ash::data_layer;
use ash::resource::manual::{ManualBulkResult, ManualContext, ManualCreate, ManualResult};

struct ManualBulkCreate;
impl ManualCreate for ManualBulkCreate {
    fn create(&self, changeset: &Changeset, _: &ManualContext) -> Result<ManualResult> {
        create_record(changeset).map(Into::into)
    }
    fn has_bulk_create(&self) -> bool {
        true
    }
    fn bulk_create(&self, changesets: Vec<Changeset>, _: &ManualContext) -> Vec<ManualBulkResult> {
        let create = |(index, changeset): (usize, &Changeset)| match create_record(changeset) {
            Ok(record) => {
                let record = record.with_metadata(map! { bulk_create_index: index });
                ManualBulkResult::Record(record.into())
            }
            Err(error) => ManualBulkResult::Error(error),
        };
        changesets.iter().enumerate().map(create).collect()
    }
}
fn create_record(changeset: &Changeset) -> Result<Record> {
    data_layer::create(changeset.resource, changeset).map_err(|error| error.error)
}
fn update_record(changeset: &Changeset) -> Result<Record> {
    data_layer::update(changeset.resource, changeset).map_err(|error| error.error)
}
resource! {
    pub TenancyManual, domain: TenancyDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :manual_create { manual |changeset, _| create_record(changeset) }
        create :manual_bulk_create { manual ManualBulkCreate }
        create :create_with_result {
            change before_action(|changeset, _| {
                let created = create_record(&changeset);
                changeset.set_result(created)
            })
        }
        update :manual_update {
            require_atomic? false
            manual |changeset, _| update_record(changeset)
        }
        update :manual_update_with_result {
            require_atomic? false
            change before_action(|changeset, _| {
                let updated = update_record(&changeset);
                changeset.set_result(updated)
            })
            manual |_, _| -> Result<Record> { unreachable!("the result was set in a hook") }
        }
        update :update_with_result {
            require_atomic? false
            change before_action(|changeset, _| {
                let updated = update_record(&changeset);
                changeset.set_result(updated)
            })
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :org_id, :string, public?: true
    }
}

fn has_tenant(record: &Record) -> bool {
    record.get_metadata("tenant") == Some(&"one".into())
}

#[test]
fn creates() {
    let resource = TenancyManual::resource();
    for action in ["manual_create", "create_with_result"] {
        let opts = tenant("one").action(action);
        let record = ash::create_input(resource, map! { name: "a" }, opts).unwrap();
        assert!(has_tenant(&record), "{action}");
        let updated = ash::update_input(&record, map! { name: "b" }, ()).unwrap();
        assert_eq!(updated["name"], "b".into());
    }
}

#[test]
fn updates() {
    for action in ["manual_update", "manual_update_with_result", "update_with_result"] {
        let record = create(TenancyManual::resource(), map! { name: "a" }, "one");
        let record = without_tenant(record);
        let opts = tenant("one").action(action);
        let record = ash::update_input(&record, map! { name: "b" }, opts).unwrap();
        assert!(has_tenant(&record), "{action}");
        assert_eq!(record["name"], "b".into());
    }
}

#[test]
fn bulk_creates() {
    for action in ["manual_create", "manual_bulk_create"] {
        let inputs = vec![map! { name: "a" }, map! { name: "b" }];
        let opts = tenant("one").return_records(true).return_errors(true);
        let result = ash::bulk_create(inputs, TenancyManual::resource(), action, opts);
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        let records = result.records.unwrap();
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(has_tenant), "{action}");
    }
}
