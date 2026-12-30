//! `documentation/how-to/prevent-concurrent-writes.livemd`

use super::*;

domain! {
    pub Addresses, validate_config_inclusion?: false;
    resources {
        resource Address {
            define :get_address, action: :read, get_by: [:id]
            define :create_address, action: :create, args: [:state, :county]
            define :update_address, action: :update
        }
        resource EveryAction
        resource SomeActions
    }
}
resource! {
    pub Address, domain: Addresses, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :version, :integer, allow_nil?: false, default: 1
        attribute :state, :string, allow_nil?: false
        attribute :county, :string, allow_nil?: false
    }
    actions {
        defaults [:read, create: [:state, :county]]

        update :update {
            accept [:state, :county]
            change optimistic_lock(:version)
        }
    }
}
resource! {
    pub EveryAction, domain: Addresses, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :version, :integer, allow_nil?: false, default: 1
    }
    changes {
        change optimistic_lock(:version), on: [:create, :update, :destroy]
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub SomeActions, domain: Addresses, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :version, :integer, allow_nil?: false, default: 1
    }
    changes {
        change optimistic_lock(:version), where: action_is([:action1, :action2])
    }
    actions {
        defaults [:read, create: :*]
        update :action1
        update :action2
        update :action3
    }
}

#[test]
fn stale_records() {
    let address = Addresses::create_address("FL", "Pinellas", (), ()).unwrap();
    let changes = map! { state: "NC", county: "Guilford" };
    Addresses::update_address(&address, changes, ()).unwrap();

    // `address` still has a version of `1`, so our optimistic lock should catch it!
    let changes = || map! { county: "Miami-Dade" };
    let error = Addresses::update_address(&address, changes(), ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    let stale = error.find(ErrorKind::StaleRecord).unwrap();
    assert_eq!(error.errors().len(), 1);
    assert_eq!(stale.get("filter").unwrap().field("version"), 1.into());

    let address = Addresses::get_address(address["id"].clone(), (), ()).unwrap();
    let updated = Addresses::update_address(&address, changes(), ()).unwrap();
    assert_eq!(updated["version"], 3.into());
    assert_eq!((&updated["state"], &updated["county"]), (&"NC".into(), &"Miami-Dade".into()));
}
#[test]
fn for_all_actions() {
    let old = ash::create_input(EveryAction, (), ()).unwrap();
    let new = ash::update_input(&old, (), ()).unwrap();
    assert!(ash::update_input(&old, (), ()).unwrap_err().has_kind(ErrorKind::StaleRecord));
    assert!(ash::destroy(&old, ()).unwrap_err().has_kind(ErrorKind::StaleRecord));
    ash::destroy(&new, ()).unwrap();
}
#[test]
fn for_a_list_of_actions() {
    let old = ash::create_input(SomeActions, (), ()).unwrap();
    let update = |action: &str| ash::update_input(&old, (), opts! { action: action });
    update("action1").unwrap();
    assert!(update("action2").unwrap_err().has_kind(ErrorKind::StaleRecord));
    update("action3").unwrap();
}
