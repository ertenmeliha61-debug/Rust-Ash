//! What `docs/data.md` promises about states.

use ash::describe::{FeatureKind, StateMachine};
use ash::prelude::*;
use ash::resource::Extension;
use ash_data::States;
use ash_data::states::{machine, next, transition_to};

enum_type! { pub Status { :placed, :paid, shipped: [label: "On its way"], :cancelled } }
resource! {
    pub Order, domain: Shop, data_layer: Ets, extensions: [States];

    resource { labels [ko: "주문", en: "Order"] }
    states {
        initial [:placed, :paid]
        transition :pay, from: :placed, to: :paid
        transition :ship, from: :paid, to: :shipped
        transition :close, from: [:placed, :paid], to: [:cancelled, :shipped]
        state :paid, labels: [ko: "결제 완료", ja: "支払い済み", en: "Paid", zh_TW: "已付款", zh_CN: "已付款"]
    }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :status, Status, public?: true
        attribute :note, :string, public?: true
    }
    actions {
        defaults [:read, create: :*, update: :*]
        create :import { accept [:note]  change transition_to(:paid) }
        create :put {
            accept [:id, :note]
            upsert? true
            upsert_fields :replace_all
        }
        update :pay { accept [:note] }
        update :ship { require_atomic? false  accept []  change |changeset, _| changeset.before_action(|c| c) }
        update :close {
            accept []
            argument :lost?, :boolean, default: false
            change transition_to(:cancelled), where: [argument_equals(:lost?, false)]
            change transition_to(:shipped), where: [argument_equals(:lost?, true)]
        }
    }
}
domain! { pub Shop; resources { resource Order } }

fn go(order: &Record, action: &str) -> Result<Record> {
    ash::update_input(order, map! {}, opts! { action: action })
}

#[test]
fn only_transitions_change_the_state() {
    Shop::domain().verify().unwrap();
    let order = ash::create_input(Order, map! {}, ()).unwrap();
    assert_eq!(order["status"], atom!("placed").into());
    assert_eq!(next(&order), [atom!("pay"), atom!("close")]);
    let error = ash::update_input(&order, map! { status: "paid" }, ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NoSuchInput), "{error}");

    // Atomic, and not: the message is the same.
    let paid = go(&order, "pay").unwrap();
    let shipped = go(&paid, "ship").unwrap();
    for (record, action, message) in [
        (&shipped, "pay", "can not go from :shipped to :paid"),
        (&shipped, "close", "can not go from :shipped to :cancelled"),
        (&order, "pay", "can not go from :shipped to :paid"),
        // The record in memory is older than the one in the table.
        (&paid, "ship", "can not go from :shipped to :shipped"),
    ] {
        let error = go(record, action).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Invalid);
        assert_eq!(error.errors()[0].get_field(), Some(atom!("status")));
        assert!(error.to_string().contains(message), "{error}");
    }

    let imported = ash::create_input(Order, map! { note: "old" }, opts! { action: "import" });
    let imported = imported.unwrap();
    assert_eq!(imported["status"], atom!("paid").into());
    let lost =
        ash::update_input(&imported, map! { "lost?": true }, opts! { action: "close" }).unwrap();
    assert_eq!(lost["status"], atom!("shipped").into());

    // An upsert does not begin again.
    let input = map! { id: lost.value("id"), note: "again" };
    let put = ash::create_input(Order, input, opts! { action: "put" }).unwrap();
    assert_eq!((&put["status"], &put["note"]), (&atom!("shipped").into(), &"again".into()));
}

#[test]
fn definitions_are_checked_and_described() {
    let error = |section: &str, f: fn(&mut ash::resource::ResourceDsl)| {
        let dsl = Order::dsl().tap(|dsl| {
            dsl.name = Atom::new(&format!("Mistake.{section}"));
            dsl.domain = None;
            f(dsl);
        });
        dsl.build().and_then(|resource| resource.verify()).unwrap_err().to_string()
    };
    let typo = error("typo", |dsl| {
        let section = dsl.sections.get_mut(&atom!("states")).unwrap();
        section.entities[1].options.put("to", atom!("shiped"));
    });
    assert!(typo.contains("`:shiped` is no state"), "{typo}");
    let never = error("never", |dsl| {
        let section = dsl.sections.get_mut(&atom!("states")).unwrap();
        section.entities[0].options.put("from", atom!("cancelled"));
        section.entities[2].options.put("to", atom!("shipped"));
    });
    assert!(never.contains("no record is ever in the state `:cancelled`"), "{never}");
    let accepted = error("accepted", |dsl| {
        let pay = dsl.actions.iter_mut().find(|action| action.name == "pay").unwrap();
        pay.accept = Some(["status"].into());
    });
    assert!(accepted.contains("only a `transition`"), "{accepted}");

    let order = Order::resource();
    let StateMachine { states, initial, transitions, .. } = machine(order).unwrap();
    assert_eq!((states.len(), initial.len(), transitions.len()), (4, 2, 3));
    assert_eq!(states[1].1.get("zh-TW"), Some("已付款"));
    assert_eq!(states[2].1.get("en"), Some("On its way"));
    let feature = &States.describe_action(order, order.action("ship").unwrap()).features[0];
    assert_eq!(feature.kind, FeatureKind::State);
    assert_eq!(feature.title.text("en"), "Order goes from Paid to On its way");
    assert_eq!(feature.title.text("ko"), "주문 상태 변경: 결제 완료 → On its way");
    assert_eq!(feature.refusal.as_ref().unwrap().status, 422);
}

#[cfg(feature = "postgres")]
mod database {
    use super::*;
    use ash_postgres::{CreateTable, Postgres, Repo};
    use std::sync::Barrier;

    resource! {
        pub Parcel, domain: Depot, data_layer: Postgres, extensions: [States];
        postgres { table "data_test_parcels" }
        states {
            field :state
            initial :packed
            transition :send, from: :packed, to: :sent
            transition :lose, from: :packed, to: :lost
        }
        attributes { uuid_primary_key :id }
        actions {
            defaults [:read, create: :*]
            update :send { accept [] }
            update :lose { require_atomic? false  accept []  change |changeset, _| changeset.before_action(|c| c) }
        }
    }
    domain! { pub Depot; resources { resource Parcel } }

    /// Two at the same time can not both win, whether the action is atomic or not.
    #[test]
    fn only_one_wins() {
        let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
            return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
        };
        Repo::connect(&url).unwrap().start();
        Postgres::drop_table(Parcel).unwrap();
        CreateTable::new(Parcel).run().unwrap();
        let parcel = ash::create_input(Parcel, map! {}, ()).unwrap();
        let start = Barrier::new(2);
        let run = |action: &'static str| {
            start.wait();
            go(&parcel, action)
        };
        let results = std::thread::scope(|scope| {
            let send = scope.spawn(|| run("send"));
            let lose = scope.spawn(|| run("lose"));
            [send.join().unwrap(), lose.join().unwrap()]
        });
        let failed: Vec<&AshError> =
            results.iter().filter_map(|result| result.as_ref().err()).collect();
        assert_eq!(failed.len(), 1, "{results:?}");
        assert!(failed[0].to_string().contains("can not go from"), "{}", failed[0]);
    }
}
