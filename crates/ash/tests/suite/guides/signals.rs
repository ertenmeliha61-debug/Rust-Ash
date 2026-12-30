//! `documentation/topics/resources/signals.md`, and `usage-rules/signals.md`

use super::*;
use ash::resource::SignalListener;
use ash::resource::change::Change;
use ash::signals::testing::{
    ReactOpts, assert_emits, capture, capture_signals, react_to_signal, refute_emits,
};
use ash::signals::{self, Delivery, DeliveryContext};
use ash::value::StructValue;
use std::cell::RefCell;
use std::sync::Arc;

signals! {
    /// What happens in the shop.
    pub ShopSignals {
        signal :order_placed {
            argument :order_id, :uuid, allow_nil?: false
            argument :customer_id, :uuid, allow_nil?: false
            argument :total, :decimal
        }
        signal :order_shipped {
            phase :after_transaction
            argument :order_id, :uuid, allow_nil?: false
        }
        signal :order_status_changed {
            argument :order_id, :uuid, allow_nil?: false
            argument :status, :atom
            argument :previous_status, :atom
            argument :changed_by, :uuid
        }
        signal :order_paid { argument :order_id, :uuid, allow_nil?: false  argument :customer, :string }
        signal :invoice_sent { argument :invoice_id, :uuid  argument :address, :string }
    }
}
signals! {
    pub LoyaltySignals { signal :points_earned { argument :customer_id, :uuid } }
}

// Listeners are found through the domain, also when their resource was not used yet
domain! {
    pub Shop;
    resources {
        resource Order {
            define :place_order, args: [:customer_id, :total], type: :create, action: :place
        }
        resource Customer
        resource Account
        resource PointsEntry
        resource LedgerEntry
        resource Task
        resource Warehouse
        resource Receipt
        resource Cart
    }
}

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
fn log(text: String) {
    LOG.with_borrow_mut(|log| log.push(text));
}

/// Emits a signal that needs a relationship.
struct EmitOrderPaid;
impl Change for EmitOrderPaid {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.after_action(|changeset, order| {
            let customer = ash::load(order.clone(), "customer", ())?;
            let name = customer.related("customer").map(|customer| customer["name"].clone());
            let payload = map! { order_id: order["id"].clone(), customer: name };
            signals::emit(changeset, ShopSignals, "order_paid", payload, ())?;
            Ok(order)
        })
    }
}
struct EmitUndeclared;
impl Change for EmitUndeclared {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.after_action(|changeset, order| {
            let payload = map! { order_id: order["id"].clone() };
            signals::emit(changeset, ShopSignals, "order_paid", payload, ())?;
            Ok(order)
        })
    }
}

resource! {
    pub Order, domain: Shop, data_layer: Ets;
    ets { private? true  transaction_group :guides_signals }
    attributes {
        uuid_primary_key :id
        attribute :total, :decimal, public?: true
        attribute :status, :atom, public?: true, default: :new
    }
    relationships { belongs_to :customer, Customer { public? true } }
    actions {
        defaults [:read]
        create :place {
            accept [:customer_id, :total]
            emit ShopSignals, :order_placed, fields: [order_id: :id]
        }
        update :change_status {
            accept [:status]
            require_atomic? false
            emit ShopSignals, :order_status_changed,
                fields: [order_id: :id],
                values: [previous_status: previous(:status), changed_by: actor(:id)],
                where: [changing(:status)]
        }
        update :ship {
            accept []
            require_atomic? false
            change set_attribute(:status, :shipped)
            emit ShopSignals, :order_shipped, phase: :after_transaction, fields: [order_id: :id]
        }
        update :record_payment {
            accept []
            require_atomic? false
            emit ShopSignals, :order_paid,
                dynamic?: true,
                description: "When the payment covers the rest of the order's total."
            change EmitOrderPaid
        }
        update :forgotten { accept []  require_atomic? false  change EmitUndeclared }
        action :send_invoice, :map {
            argument :invoice_id, :uuid, allow_nil?: false
            emit ShopSignals, :invoice_sent, fields: [address: :sent_to]
            run |_input, _context| Ok(map! { sent_to: "a@b.c" })
        }
    }
}
resource! {
    pub Customer, domain: Shop, data_layer: Ets;
    ets { private? true  transaction_group :guides_signals }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :active, :boolean, default: true
        attribute :ordered, :integer, default: 0
    }
    signals_in {
        from ShopSignals {
            on :order_placed, :mark_ordered, read_action: :active, get_by: [id: :customer_id]
        }
    }
    actions {
        defaults [:read]
        read :active { filter expr(active)  pagination keyset?: true, required?: false }
        update :mark_ordered { change increment(:ordered) }
    }
}
resource! {
    pub Cart, domain: Shop, data_layer: Ets;
    ets { private? true  transaction_group :guides_signals }
    attributes { uuid_primary_key :id  attribute :customer_id, :uuid }
    signals_in {
        from ShopSignals {
            on :order_placed, :clear, read_action: :for_customer, args: [:customer_id]
        }
    }
    actions {
        defaults [:read]
        read :for_customer {
            argument :customer_id, :uuid, allow_nil?: false
            filter expr(customer_id == ^arg(:customer_id))
        }
        destroy :clear
    }
}
resource! {
    pub Account, domain: Shop, data_layer: Ets;
    ets { private? true  transaction_group :guides_signals }
    attributes {
        uuid_primary_key :id
        attribute :customer_id, :uuid
        attribute :points, :integer, default: 0
    }
    signals_in {
        from ShopSignals { on :order_placed, :award_points, get_by: [customer_id: :customer_id] }
    }
    actions { defaults [:read]  update :award_points { change increment(:points, amount: 10) } }
}
// Only signals can add points.
resource! {
    pub PointsEntry, domain: Shop, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :guides_signals }
    attributes {
        uuid_primary_key :id
        attribute :customer_id, :uuid, public?: true
        attribute :path, {:array, :map}
    }
    signals_in { from ShopSignals { on :order_placed, :earn_points } }
    actions {
        defaults [:read]
        create :earn_points {
            accept [:customer_id]
            emit LoyaltySignals, :points_earned
        }
    }
    policies {
        policy action_type(:read) { authorize_if always() }
        policy action(:earn_points) { authorize_if signal_in(ShopSignals, :order_placed) }
    }
}
// The same action listens twice
resource! {
    pub LedgerEntry, domain: Shop, data_layer: Ets;
    ets { private? true  transaction_group :guides_signals }
    attributes { uuid_primary_key :id  attribute :account_id, :uuid, public?: true }
    signals_in {
        from ShopSignals {
            on :order_placed, :record_buyer_entry,
                action: :record_entry,
                inputs: [account_id: :customer_id]
            on :order_placed, :record_order_entry,
                action: :record_entry,
                inputs: [account_id: :order_id]
        }
    }
    actions { defaults [:read]  create :record_entry { accept [:account_id] } }
}
resource! {
    pub Task, domain: Shop, data_layer: Ets;
    ets { private? true  transaction_group :guides_signals }
    attributes {
        uuid_primary_key :id
        attribute :reference, :uuid, public?: true
        attribute :order_id, :uuid, public?: true
        attribute :source_signal_id, :uuid, public?: true
    }
    signals_in {
        from ShopSignals {
            // sets `reference` from the signal's `order_id`
            on :order_placed, :open_task, inputs: [reference: :order_id]
            // records which signal created the record
            on :order_placed, :log, inputs: [:order_id, source_signal_id: :signal_id]
        }
    }
    actions {
        defaults [:read]
        create :open_task { accept [:reference] }
        create :log { accept [:order_id, :source_signal_id] }
    }
}
resource! {
    pub Warehouse, domain: Shop;
    signals_in {
        from ShopSignals {
            on :order_placed, :notify_warehouse
            on :order_placed, :notify_all, batch?: true
            on :order_shipped, :complain
        }
        from LoyaltySignals { on :points_earned, :observe }
    }
    actions {
        action :notify_warehouse {
            argument :signal, ShopSignals::payload("order_placed"), allow_nil?: false
            run |input, _context| {
                let signal = input.get_argument("signal");
                if signal.field("total").to_string() == "666" {
                    return Err("the warehouse is closed".into());
                }
                log(format!("pack {}", signal.field("total")));
                Ok(())
            }
        }
        action :notify_all {
            argument :signals, {:array, ShopSignals::payload("order_placed")}, allow_nil?: false
            run |input, _context| {
                log(format!("{} orders", input.get_argument("signals").wrap_list().len()));
                Ok(())
            }
        }
        action :complain {
            argument :signal, ShopSignals::payload("order_shipped"), allow_nil?: false
            run |_input, _context| Err::<(), _>("this is too heavy".into())
        }
        action :observe {
            argument :signal, LoyaltySignals::payload("points_earned"), allow_nil?: false
            run |input, _context| {
                let path = input.context.get_name("signal_path").cloned().unwrap_or_default();
                for entry in path.wrap_list() {
                    log(format!("{}: {}", entry.field("signal"), entry.field("action")));
                }
                Ok(())
            }
        }
    }
}

/// Runs listeners later, in a job.
struct JobDelivery {
    queue: Atom,
}
impl Delivery for JobDelivery {
    fn key(&self) -> Value {
        Value::tuple([atom!("JobDelivery"), self.queue])
    }
    fn deliver(
        &self,
        signals: &[StructValue],
        listeners: &[Arc<SignalListener>],
        _: &DeliveryContext,
    ) -> Result<()> {
        for listener in listeners {
            log(format!("{} of {} in {}", listener.name, signals.len(), self.queue));
        }
        Ok(())
    }
}
resource! {
    pub Receipt, domain: Shop, data_layer: Ets;
    ets { private? true  transaction_group :guides_signals }
    attributes { uuid_primary_key :id  attribute :order_id, :uuid, public?: true }
    signals_in {
        from ShopSignals {
            // Runs in the transaction of the emitter
            on :order_placed, :record_sale
            // Runs in a job
            on :order_placed, :send_receipt, delivery: {JobDelivery, queue: :mailers}
        }
    }
    actions {
        defaults [:read]
        create :record_sale { accept [:order_id] }
        create :send_receipt { accept [:order_id] }
    }
}

fn customer() -> Record {
    create(Customer, map! { name: "Ada" })
}
fn place(customer: &Record) -> Record {
    Shop::place_order(&customer["id"], 100, (), ()).unwrap()
}
fn update(order: &Record, action: &str, input: Map, options: Opts) -> Result<Record> {
    ash::update(Changeset::for_update(order, action, input, options), ())
}

#[test]
fn emitting() {
    let customer = customer();
    let (order, signal) =
        assert_emits(ShopSignals, "order_placed", map! { total: 100 }, || place(&customer));
    assert_eq!(signal.get("order_id"), Some(&order["id"]));
    assert_eq!(signal.get("customer_id"), Some(&customer["id"]));
    assert_eq!(signal.get("signal_id").unwrap().as_str().unwrap().len(), 36);

    let options = || opts! { actor: map! { id: customer["id"].clone() } };
    let expected = map! {
        order_id: order["id"].clone(),
        status: atom!("paid"),
        previous_status: atom!("new"),
        changed_by: customer["id"].clone(),
    };
    let paid = || map! { status: atom!("paid") };
    let (order, _) = assert_emits(ShopSignals, "order_status_changed", expected, || {
        update(&order, "change_status", paid(), options()).unwrap()
    });
    // Not when the status stays the same
    refute_emits(ShopSignals, "order_status_changed", (), || {
        update(&order, "change_status", paid(), options()).unwrap()
    });

    let invoice = ash::uuid::generate();
    let input = map! { invoice_id: &invoice };
    let expected = map! { invoice_id: &invoice, address: "a@b.c" };
    assert_emits(ShopSignals, "invoice_sent", expected, || {
        ash::run_action(ActionInput::for_action(Order, "send_invoice", input, ()), ()).unwrap()
    });
}

#[test]
fn emitting_from_code() {
    let order = place(&customer());
    assert_emits(ShopSignals, "order_paid", map! { customer: "Ada" }, || {
        update(&order, "record_payment", map! {}, opts! {}).unwrap()
    });
    let error = update(&order, "forgotten", map! {}, opts! {}).unwrap_err();
    assert!(error.to_string().contains("does not emit"), "{error}");
}

#[test]
fn emits_are_checked() {
    let check = |emit: ash::resource::Emit| {
        use ash::resource::{Attribute, Resource, ResourceDsl};
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut action = Action::new(ash::resource::ActionType::Create, "create");
        action.steps.push(ash::resource::ActionStep::Emit(emit));
        let dsl = ResourceDsl::new(format!("guides.Emitting{number}"))
            .add(Attribute::uuid_primary_key("id"))
            .add(action);
        dsl.build().and_then(|resource: Resource| resource.verify()).unwrap_err().to_string()
    };
    let emit = |signal: &str| ash::resource::Emit::new(ShopSignals::signals(), signal);
    let error = check(emit("order_shiped"));
    assert!(error.contains("order_shiped"), "{error}");
    let error = check(emit("order_shipped"));
    assert!(error.contains("after_transaction"), "{error}");
    let error = check(emit("order_placed"));
    assert!(error.contains("order_id"), "{error}");
}

#[test]
fn listeners() {
    let customer = customer();
    let account = create(Account, map! { customer_id: customer["id"].clone() });
    for owner in [&customer["id"], &ash::uuid::generate().into()] {
        create(Cart, map! { customer_id: owner });
    }
    LOG.take();
    let captured = capture_signals();
    let order = place(&customer);
    let signal = captured.assert_emitted(ShopSignals, "order_placed", ());
    let log = LOG.take();
    for expected in [
        "pack 100",
        "1 orders",
        "send_receipt of 1 in mailers",
        "points_earned: earn_points",
        "order_placed: place",
    ] {
        assert!(log.iter().any(|entry| entry == expected), "{expected} in {log:?}");
    }
    let id = || order["id"].clone();
    assert_eq!(ash::reload(&account, ()).unwrap()["points"], 10.into());
    assert_eq!(ash::reload(&customer, ()).unwrap()["ordered"], 1.into());
    assert_eq!(ash::count(Cart, ()).unwrap(), 1);
    assert_eq!(read(Receipt, "order_id"), [id()]);
    let mut entries = [customer["id"].clone(), id()];
    entries.sort();
    assert_eq!(read_sorted(LedgerEntry, "account_id"), entries);
    assert_eq!(read(Query::new(Task).filter(expr!(not is_nil(reference))), "reference"), [id()]);
    let logged = Query::new(Task).filter(expr!(order_id == ^id()));
    assert_eq!(read(logged, "source_signal_id"), [signal.get("signal_id").unwrap().clone()]);

    // Nobody can do that directly, also not the one who placed the order
    assert_eq!(read(PointsEntry, "customer_id"), [customer["id"].clone()]);
    let input = map! { customer_id: customer["id"].clone() };
    let entry = Changeset::for_create(PointsEntry, "earn_points", input, ());
    let error = ash::create(entry, opts! { actor: customer.clone() }).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden);

    // Without any record that is selected, nothing happens
    let inactive = create(Customer, map! { active: false });
    place(&inactive);
    assert_eq!(ash::reload(&inactive, ()).unwrap()["ordered"], 0.into());
}

#[test]
fn in_bulk() {
    let customer = customer();
    let inputs = [1, 2, 3].map(|total| map! { customer_id: customer["id"].clone(), total: total });
    LOG.take();
    let run = || ash::bulk_create(inputs.to_vec(), Order, "place", opts! { return_errors: true });
    let (result, emitted) = capture(run);
    assert!(result.is_success(), "{result:?}");
    assert_eq!(emitted.iter().filter(|emitted| emitted.name == "order_placed").count(), 3);
    let log = LOG.take();
    assert!(log.contains(&"3 orders".to_owned()), "{log:?}");
    assert!(log.contains(&"send_receipt of 3 in mailers".to_owned()), "{log:?}");
    // Updates run once for all signals with the same `args` and `inputs`
    assert_eq!(ash::reload(&customer, ()).unwrap()["ordered"], 1.into());
}

#[test]
fn failing_listeners() {
    let customer = customer();
    let error = Shop::place_order(&customer["id"], 666, (), ()).unwrap_err();
    assert!(error.to_string().contains("the warehouse is closed"), "{error}");
    assert_eq!(read(Order, "id"), []);
    assert_eq!(read(Receipt, "id"), []);

    // The signal is emitted once everything was committed
    let order = place(&customer);
    let error = update(&order, "ship", map! {}, opts! {}).unwrap_err();
    assert!(error.to_string().contains("this is too heavy"), "{error}");
    assert_eq!(ash::reload(&order, ()).unwrap()["status"], atom!("shipped").into());
}

#[test]
fn testing_listeners() {
    let customer = customer();
    let account = create(Account, map! { customer_id: customer["id"].clone() });
    let order = ash::uuid::generate();
    let payload = || map! { order_id: &order, customer_id: customer["id"].clone() };
    react_to_signal(ShopSignals, "order_placed", payload(), ReactOpts::new().only(Account))
        .unwrap();
    assert_eq!(ash::reload(&account, ()).unwrap()["points"], 10.into());
    assert_eq!(ash::reload(&customer, ()).unwrap()["ordered"], 0.into());

    let only = || ReactOpts::new().only(Receipt);
    LOG.take();
    react_to_signal(ShopSignals, "order_placed", payload(), only()).unwrap();
    assert_eq!(LOG.take(), ["send_receipt of 1 in mailers"]);
    assert_eq!(ash::count(Receipt, ()).unwrap(), 1);
    react_to_signal(ShopSignals, "order_placed", payload(), only().inline(true)).unwrap();
    assert_eq!(ash::count(Receipt, ()).unwrap(), 3);

    let captured = capture_signals();
    captured.refute_emitted(ShopSignals, "order_placed", ());
    place(&customer);
    captured.assert_emitted(ShopSignals, "order_placed", map! { total: 100 });
}
