//! All extensions on one resource, in PostgreSQL.
#![cfg(feature = "postgres")]

use ash::describe::FeatureKind;
use ash::prelude::*;
use ash_data::{Archive, History, Search, States, history};
use ash_jobs::Jobs;
use ash_postgres::{CreateTable, Postgres, Repo};

resource! {
    pub Order, domain: Shop, data_layer: Postgres, extensions: [States, Archive, History, Search, Jobs];
    postgres { table "data_test_orders" }

    states {
        initial :placed
        transition :pay, from: :placed, to: :paid
        transition :destroy, from: :placed, to: :cancelled
    }
    archive { keep_days 90 }
    history { ignore [:updated_at] }
    search { fields [:customer, :note] }
    jobs { schedule :purge_expired, cron: "0 4 * * *", timezone: "Asia/Seoul" }

    attributes {
        uuid_primary_key :id
        attribute :customer, :string, public?: true
        attribute :note, :string, public?: true
        update_timestamp :updated_at
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        update :pay { accept [] }
    }
}
domain! { pub Shop; resources { resource Order } }

/// The order of the extensions does not matter.
#[test]
fn extensions_know_each_other() {
    Shop::domain().verify().unwrap();
    let reversed = Order::dsl().tap(|dsl| {
        dsl.name = atom!("Reversed");
        dsl.domain = None;
        dsl.extensions.reverse();
    });
    let reversed = reversed.build().unwrap();
    reversed.verify().unwrap();
    for resource in [Order::resource(), reversed] {
        let kinds = |action: &str| -> Vec<FeatureKind> {
            let action = resource.action(action).unwrap();
            let described =
                resource.extensions().into_iter().map(|e| e.describe_action(resource, action));
            described.flat_map(|description| description.features).map(|f| f.kind).collect()
        };
        assert_eq!(kinds("destroy").len(), 3);
        assert_eq!(kinds("search_text").len(), 2);
        assert!(resource.action("restore").is_some_and(|action| !action.require_atomic));
        let filter = format!("{:?}", resource.action("search_text").unwrap().filter);
        assert!(filter.contains("archived_at"), "{filter}");
    }

    let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
        return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
    };
    Repo::connect(&url).unwrap().start();
    Postgres::drop_table(Order).unwrap();
    CreateTable::new(Order).run().unwrap();
    // Another test makes this table as well.
    let _ = CreateTable::new(history::Version).run();

    let order = |name: &str| ash::create_input(Order, map! { customer: name }, ()).unwrap();
    let find = |text: &str| {
        let query = Query::new(Order).for_read("search_text", map! { query: text }, ());
        ash::read(query, ()).unwrap().len()
    };
    let (hana, paid) = (order("김하나"), order("Ada Lovelace"));
    let paid = ash::update_input(&paid, (), opts! { action: "pay" }).unwrap();
    assert_eq!((find("하나"), find("ada")), (1, 1));
    let error = ash::destroy(&paid, ()).unwrap_err();
    assert!(error.to_string().contains("can not go from :paid to :cancelled"), "{error}");

    ash::destroy(&hana, ()).unwrap();
    assert_eq!(find("하나"), 0);
    let version = history::of(&hana).unwrap().remove(0);
    assert_eq!(version["action"], "destroy".into());
    assert_eq!(version["changes"].field("status").field("to"), "cancelled".into());
    let expired = ActionInput::for_action(Order, "purge_expired", map! {}, ());
    assert_eq!(ash::run_action(expired, ()).unwrap(), Value::from(0));
}
