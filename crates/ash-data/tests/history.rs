//! What `docs/data.md` promises about the history.

use ash::describe::{FeatureKind, Place};
use ash::prelude::*;
use ash::resource::{BulkStrategy, Extension};
use ash_data::{Archive, History, history};

resource! {
    pub Account, domain: Bank, data_layer: Ets, extensions: [Archive, History];

    history { ignore [:updated_at]  store_input? true }
    attributes {
        uuid_primary_key :id
        attribute :owner, :string, public?: true
        attribute :limit, :decimal, public?: true
        attribute :pin, :string, public?: true, sensitive?: true
        update_timestamp :updated_at
    }
    identities { identity :owner, [:owner], pre_check_with: Bank }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        create :open { accept [:owner, :limit]  upsert? true  upsert_identity :owner }
        update :raise { accept []  change atomic_update(:limit, expr(limit + 1)) }
    }
}
domain! { pub Bank; resources { resource Account } }

fn change(version: &Record, field: &str) -> (Value, Value) {
    let change = version["changes"].field(field);
    (change.field("from"), change.field("to"))
}

#[test]
fn every_write_adds_a_version() {
    Bank::domain().verify().unwrap();
    let account = ash::create_input(Account, map! { owner: "Ada", pin: "1234" }, ()).unwrap();
    let context = map! { shared: map! { request_id: "req-1" } };
    let opts = opts! { actor: map! { id: 7 }, context: context };
    let account = ash::update_input(&account, map! { limit: "10.5", pin: "9" }, opts).unwrap();
    let latest = |record: &Record| history::of(record).unwrap().remove(0);

    let version = latest(&account);
    assert_eq!(change(&version, "limit"), (Value::Nil, "10.5".into()));
    assert_eq!(version["changes"].field("pin").field("changed"), true.into());
    assert!(!format!("{version:?}").contains("1234"));
    assert_eq!(version["input"].field("pin"), "(hidden)".into());
    assert_eq!(version["actor_key"], "7".into());
    assert_eq!(version["request_id"], "req-1".into());
    assert!(version["changes"].get_field("updated_at").is_none());

    // Atomic, in bulk, by an upsert, into the archive and back.
    let raised = ash::update_input(&account, (), opts! { action: "raise" }).unwrap();
    assert_eq!(change(&latest(&raised), "limit"), ("10.5".into(), "11.5".into()));
    ash::bulk_update(
        Query::new(Account),
        "update",
        map! { limit: "20" },
        opts! { return_errors: true, strategy: &[BulkStrategy::Stream] },
    )
    .into_result()
    .unwrap();
    assert_eq!(change(&latest(&account), "limit"), ("11.5".into(), "20".into()));
    ash::create_input(Account, map! { owner: "Ada", limit: "30" }, opts! { action: "open" })
        .unwrap();
    assert_eq!(change(&latest(&account), "limit"), ("20".into(), "30".into()));
    ash::destroy(&account, ()).unwrap();
    let version = latest(&account);
    assert_eq!(version["action_type"], "destroy".into());
    assert!(change(&version, "archived_at").0.is_nil());

    // Nothing has changed.
    let other = ash::create_input(Account, map! { owner: "Bob" }, ()).unwrap();
    ash::update_input(&other, map! { owner: "Bob" }, ()).unwrap();
    assert_eq!(history::of(&other).unwrap().len(), 1);
    assert_eq!(history::of(&account).unwrap().len(), 6);
}

#[test]
fn it_says_what_it_does() {
    let account = Account::resource();
    let feature = &History.describe_action(account, account.action("open").unwrap()).features[0];
    assert_eq!((feature.place, feature.kind), (Place::After, FeatureKind::History));
    assert_eq!(feature.notes.len(), 3);
    assert_eq!(
        feature.notes[1].text("en"),
        "pin: only the fact that it has changed, not the value"
    );
}

#[cfg(feature = "postgres")]
mod database {
    use super::*;
    use ash_postgres::{CreateTable, Postgres, Repo};

    resource! {
        pub Invoice, domain: Billing, data_layer: Postgres, extensions: [History];
        postgres { table "data_test_invoices" }
        attributes {
            uuid_primary_key :id
            attribute :total, :decimal, public?: true
            attribute :due, :date, public?: true
        }
        actions {
            defaults [:read, :destroy, create: :*, update: :*]
            update :fail {
                accept [:total]
                change after_action(|_, record: Record, _| match record["total"].is_nil() {
                    true => Ok(record),
                    false => Err(AshError::unknown("the printer is on fire")),
                })
            }
        }
    }
    domain! { pub Billing; resources { resource Invoice } }

    #[test]
    fn versions_belong_to_the_transaction() {
        let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
            return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
        };
        Repo::connect(&url).unwrap().start();
        for resource in [Invoice::resource(), history::Version::resource()] {
            Postgres::drop_table(resource).unwrap();
            CreateTable::new(resource).run().unwrap();
        }
        let input = map! { total: "12.50", due: "2027-01-31" };
        let invoice = ash::create_input(Invoice, input, ()).unwrap();
        let failed = ash::update_input(&invoice, map! { total: "1" }, opts! { action: "fail" });
        assert!(failed.is_err());
        assert_eq!(history::of(&invoice).unwrap().len(), 1);

        // Another transaction has changed it since it was read.
        ash::update_input(&invoice, map! { total: "13" }, ()).unwrap();
        ash::update_input(&invoice, map! { total: "14" }, ()).unwrap();
        ash::destroy(&invoice, ()).unwrap();
        let versions = history::of(&invoice).unwrap();
        assert_eq!(versions.len(), 4);
        assert_eq!(change(&versions[1], "total"), ("13".into(), "14".into()));
        assert_eq!(change(&versions[0], "due"), ("2027-01-31".into(), Value::Nil));

        let statements = CreateTable::new(history::Version).statements().unwrap().join(";\n");
        let normal = |sql: &str| {
            sql.replace([';', '\n'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
        };
        assert_eq!(normal(&statements), normal(history::TABLE));
    }
}
