//! Tests of signals: emitting, listening, and the test helpers.

use ash::prelude::*;
use ash::resource::change::{BatchItem, Change};
use ash::resource::{ActionType, BulkStrategy, SignalListener, SignalPhase};
use ash::signals;
use ash::signals::testing::{
    Only, ReactOpts, assert_emits, capture, capture_signals, react_to_signal, refute_emits,
};
use ash::signals::{Delivery, DeliveryContext, Signal, SignalPathEntry, SignalsDef, SignalsRef};
use ash::value::StructValue;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

mod graph;

// Listeners are found through the domain, also when their resource was not used before.
domain! {
    SignalsDomain;
    resources {
        allow_unregistered? true
        resource CartItem
        resource Comment
        resource Customer
        resource FeedItem
        resource LedgerEntry
        resource OrderAudit
        resource PathRecord
        resource PathTarget
        resource QueuedReceipt
        resource Receipt
        resource SignalLog
    }
}

/// Something that a listener or delivery did in this thread.
#[derive(Clone, Debug)]
enum Seen {
    Listened(&'static str, Value),
    Observed(Value),
    Audited(Vec<Value>),
    Delivered(Vec<StructValue>, Vec<Arc<SignalListener>>, Value, DeliveryContext),
}
thread_local! {
    static SEEN: RefCell<Vec<Seen>> = const { RefCell::new(vec![]) };
}
fn see(seen: Seen) {
    SEEN.with_borrow_mut(|all| all.push(seen));
}
fn seen() -> Vec<Seen> {
    SEEN.take()
}

signals! {
    Signals {
        signal :post_created {
            phase :after_action
            argument :post_id, :uuid, allow_nil?: false
            argument :title, :string
        }
        signal :post_archiving {
            phase :before_action
            argument :post_id, :uuid, allow_nil?: false
        }
    }
}
signals! {
    OrderSignals {
        signal :order_placed {
            argument :order_id, :uuid, allow_nil?: false
            argument :customer_id, :uuid, allow_nil?: false
            argument :note, :string
        }
    }
}
signals! {
    DeliverySignals {
        signal :queued { argument :order_id, :uuid, allow_nil?: false }
        signal :failing {}
    }
}

/// Remembers what it is asked to deliver, and does not run the listeners.
struct RecordingDelivery {
    queue: &'static str,
    fail: bool,
}
impl Delivery for RecordingDelivery {
    fn key(&self) -> Value {
        Value::tuple([Value::atom("RecordingDelivery"), self.queue.into(), self.fail.into()])
    }
    fn deliver(
        &self,
        signals: &[StructValue],
        listeners: &[Arc<SignalListener>],
        context: &DeliveryContext,
    ) -> Result<()> {
        let queue = self.queue.into();
        see(Seen::Delivered(signals.to_vec(), listeners.to_vec(), queue, context.clone()));
        if self.fail { Err("delivery failed".into()) } else { Ok(()) }
    }
}

resource! {
    QueuedReceipt, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :order_id, :uuid, public?: true
    }
    signals_in {
        from DeliverySignals {
            on :queued, :record, delivery: (RecordingDelivery { queue: "orders", fail: false })
            on :queued, :record_now, action: :record
            on :failing, :record_failing {
                action :record
                delivery (RecordingDelivery { queue: "", fail: true })
            }
        }
    }
    actions {
        defaults [:read]
        create :record { accept [:order_id] }
    }
}
// Listens to the same signal twice, with the same action.
resource! {
    LedgerEntry, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :account_id, :uuid, public?: true
    }
    signals_in {
        from OrderSignals {
            on :order_placed, :record_for_order, action: :record, inputs: [account_id: :order_id]
            on :order_placed, :record_for_customer {
                action :record
                inputs [account_id: :customer_id]
            }
        }
    }
    actions {
        defaults [:read]
        create :record { accept [:account_id] }
    }
}
// `signal_id` is only set from the signal when it is mapped explicitly.
resource! {
    SignalLog, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :order_id, :uuid, public?: true
        attribute :signal_id, :uuid, public?: true
        attribute :source_signal_id, :uuid, public?: true
    }
    signals_in {
        from OrderSignals {
            on :order_placed, :log_unmapped
            on :order_placed, :log_mapped, inputs: [:order_id, source_signal_id: :signal_id]
        }
    }
    actions {
        defaults [:read]
        create :log_unmapped { accept [:order_id, :signal_id] }
        create :log_mapped { accept [:order_id, :source_signal_id] }
    }
}
resource! {
    Receipt, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :order_id, :uuid, public?: true
        attribute :note, :string, public?: true
    }
    signals_in { from OrderSignals { on :order_placed, :record } }
    validations { validate attribute_does_not_equal(:note, "fail") }
    actions {
        defaults [:read]
        create :record { accept [:order_id, :note] }
    }
}
resource! {
    Customer, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :status, :string, public?: true, default: "new"
    }
    // Banned customers are not marked, because the read action filters them out.
    signals_in {
        from OrderSignals {
            on :order_placed, :mark_ordered, read_action: :active, get_by: [id: :customer_id]
        }
    }
    actions {
        defaults [:read, create: [:status]]
        read :active { filter expr(status != "banned") }
        update :mark_ordered { change set_attribute(:status, "ordered") }
    }
}
resource! {
    CartItem, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :customer_id, :uuid, public?: true
    }
    signals_in {
        from OrderSignals {
            on :order_placed, :clear, read_action: :for_customer, args: [:customer_id]
        }
    }
    actions {
        defaults [:read, create: [:customer_id]]
        read :for_customer {
            argument :customer_id, :uuid, allow_nil?: false
            filter expr(customer_id == ^arg(:customer_id))
        }
        destroy :clear
    }
}
resource! {
    OrderAudit, domain: SignalsDomain;
    signals_in { from OrderSignals { on :order_placed, :log, batch?: true } }
    actions {
        action :log {
            argument :signals, {:array, OrderSignals::payload("order_placed")}, allow_nil?: false
            run |input, _context| {
                let signals = input.get_argument("signals").wrap_list();
                see(Seen::Audited(signals.iter().map(|s| s.field("order_id")).collect()));
                Ok(())
            }
        }
    }
}

signals! {
    ArticleSignals {
        signal :article_published {
            argument :article_id, :uuid, allow_nil?: false
            argument :title, :string
            argument :previous_title, :string
            argument :by, :string
        }
        signal :article_drafting {
            phase :before_action
            argument :title, :string, allow_nil?: false
        }
        signal :article_committed {
            phase :after_transaction
            argument :article_id, :uuid, allow_nil?: false
        }
        signal :digest_requested { argument :topic, :string, allow_nil?: false }
    }
}
resource! {
    Article, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :publish {
            primary? true
            accept [:title]
            emit ArticleSignals, :article_published {
                fields [article_id: :id]
                values [by: actor(:name)]
                description "Whenever an article is published."
            }
        }
        update :rename {
            accept [:title]
            emit ArticleSignals, :article_published, fields: [:title, article_id: :id]
        }
        update :retitle {
            accept [:title]
            require_atomic? false
            emit ArticleSignals, :article_published {
                fields [:title, article_id: :id]
                values [previous_title: previous(:title)]
            }
        }
        create :draft {
            accept [:title]
            emit ArticleSignals, :article_drafting, phase: :before_action
        }
        create :commit {
            accept [:title]
            emit ArticleSignals, :article_committed {
                phase :after_transaction
                fields [article_id: :id]
            }
        }
        update :commit_update {
            accept [:title]
            require_atomic? false
            emit ArticleSignals, :article_committed {
                phase :after_transaction
                fields [article_id: :id]
            }
        }
        destroy :retract {
            require_atomic? false
            emit ArticleSignals, :article_committed {
                phase :after_transaction
                fields [article_id: :id]
            }
        }
        action :request_digest {
            argument :topic, :string, allow_nil?: false
            emit ArticleSignals, :digest_requested
            run |_input, _context| Ok(())
        }
    }
}

/// Emits all signals of a batch together.
struct EmitPostsCreated;
impl Change for EmitPostsCreated {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        changesets
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        let payload =
            |(_, post): &(Changeset, Record)| map! { post_id: &post["id"], title: &post["title"] };
        let payloads = results.iter().map(payload).collect();
        let subject = &results[0].0;
        match signals::emit_many(subject, Signals::signals(), "post_created", payloads, ()) {
            Ok(()) => results.into_iter().map(|(_, post)| BatchItem::Ok(post)).collect(),
            Err(error) => vec![BatchItem::Error(error)],
        }
    }
}
resource! {
    Post, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:title]
            argument :emit_as, :term
            argument :emit_scope, :term
            emit Signals, :post_created, dynamic?: true
            // Emits from a hook that is not the first one.
            change after_action(|_, post, _| Ok(post))
            change |changeset, _context| {
                changeset.after_action(|changeset, post: Record| {
                    let payload = map! { post_id: &post["id"], title: &post["title"] };
                    let mut opts = Opts::new();
                    opts.actor = changeset.fetch_argument("emit_as");
                    if let Some(Value::Map(scope)) = changeset.fetch_argument("emit_scope") {
                        opts = opts.scope(Map::clone(&scope));
                    }
                    signals::emit(changeset, Signals, "post_created", payload, opts)?;
                    Ok(post)
                })
            }
        }
        create :create_in_batches {
            accept [:title]
            emit Signals, :post_created, dynamic?: true
            change EmitPostsCreated
        }
        create :emit_in_wrong_phase {
            accept [:title]
            emit Signals, :post_created, dynamic?: true
            change |changeset, _context| {
                changeset.before_action(|changeset: Changeset| {
                    let payload = map! { post_id: ash::uuid::generate() };
                    let result = signals::emit(
                        &changeset, Signals::signals(), "post_created", payload, (),
                    );
                    match result {
                        Ok(()) => changeset,
                        Err(error) => changeset.add_error(error),
                    }
                })
            }
        }
        action :announce, :string {
            emit Signals, :post_created, dynamic?: true
            emit OrderSignals, :order_placed, dynamic?: true
            emit DeliverySignals, :queued, dynamic?: true
            emit DeliverySignals, :failing, dynamic?: true
            run |_input, _context| Ok("announced")
        }
        update :archive {
            require_atomic? false
            emit Signals, :post_archiving, phase: :before_action, dynamic?: true
            change |changeset, _context| {
                changeset.before_action(|changeset: Changeset| {
                    let payload = map! { post_id: changeset.get_data("id") };
                    signals::emit(
                        &changeset, Signals::signals(), "post_archiving", payload, (),
                    )
                    .unwrap();
                    changeset
                })
            }
        }
    }
}
resource! {
    NotEmitter, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions {
        create :create {
            change |changeset, _context| {
                changeset.after_action(|changeset, record: Record| {
                    let payload = map! { post_id: &record["id"] };
                    signals::emit(changeset, Signals, "post_created", payload, ())?;
                    Ok(record)
                })
            }
        }
    }
}
resource! {
    Comment, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :post_id, :uuid, public?: true
        attribute :body, :string, public?: true
    }
    signals_in { from Signals { on :post_created, :welcome } }
    actions {
        defaults [:read, create: [:post_id, :body]]
        action :welcome {
            argument :signal, Signals::payload("post_created"), allow_nil?: false
            run |input, context| {
                let signal = input.get_argument("signal");
                let title = signal.field("title");
                see(Seen::Listened("welcome", title.clone()));
                let actor = context.actor().field("name");
                let actor = if actor.is_nil() { "nobody".into() } else { actor.to_string() };
                let body = format!("Welcome to {title}, from {actor}");
                let input = map! { post_id: signal.field("post_id"), body: body };
                ash::create(Changeset::for_create(Comment, "create", input, ()), ())?;
                Ok(())
            }
        }
    }
}
resource! {
    FeedItem, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :post_id, :uuid, public?: true
    }
    signals_in {
        from Signals {
            on :post_created, :add
            on :post_archiving, :remove
        }
    }
    actions {
        defaults [:read, create: [:post_id]]
        action :add {
            argument :signal, Signals::payload("post_created"), allow_nil?: false
            run |input, _context| {
                let signal = input.get_argument("signal");
                see(Seen::Listened("add", signal.field("title")));
                if signal.field("title") == Value::from("fail") {
                    return Err("feed is closed".into());
                }
                let input = map! { post_id: signal.field("post_id") };
                ash::create(Changeset::for_create(FeedItem, "create", input, ()), ())?;
                Ok(())
            }
        }
        action :remove {
            argument :signal, Signals::payload("post_archiving"), allow_nil?: false
            run |input, _context| {
                see(Seen::Listened("remove", input.get_argument("signal").field("post_id")));
                Ok(())
            }
        }
    }
}

signals! {
    PathSignals {
        signal :started {
            argument :run_id, :uuid, allow_nil?: false
            argument :target_id, :uuid
        }
        signal :relayed { argument :run_id, :uuid, allow_nil?: false }
    }
}
resource! {
    PathRun, domain: SignalsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :target_id, :uuid, public?: true
    }
    actions {
        create :start {
            accept [:target_id]
            emit PathSignals, :started, fields: [run_id: :id]
        }
    }
}
struct StoreSignalPath;
impl Change for StoreSignalPath {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let path = changeset.context.get_atom("signal_path").cloned();
        changeset.force_change_attribute("signal_path", path)
    }
}
// Stores the signal path of each listener. Only signals may run its actions.
resource! {
    PathRecord, domain: SignalsDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :run_id, :uuid, public?: true
        attribute :signal_path, :term, public?: true
    }
    signals_in {
        from PathSignals {
            on :started, :record_started, action: :record
            on :started, :observe
            on :started, :relay
            on :relayed, :record_relayed
        }
    }
    policies {
        policy action([:record, :observe, :relay]) {
            authorize_if signal_in(PathSignals, :started)
        }
        policy action(:record_relayed) { authorize_if signal_in(PathSignals, :relayed) }
    }
    actions {
        defaults [:read]
        create :record { accept [:run_id]  change StoreSignalPath }
        // A listener that emits a signal of its own.
        create :relay {
            accept [:run_id]
            change StoreSignalPath
            emit PathSignals, :relayed
        }
        create :record_relayed { accept [:run_id]  change StoreSignalPath }
        action :observe {
            argument :signal, PathSignals::payload("started"), allow_nil?: false
            run |input, _context| {
                see(Seen::Observed(input.context.get_atom("signal_path").cloned().into()));
                Ok(())
            }
        }
    }
}
resource! {
    PathTarget, domain: SignalsDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :signal_path, :term, public?: true
    }
    signals_in { from PathSignals { on :started, :touch, get_by: [id: :target_id] } }
    // The read that selects the records to update is run by the signal too.
    policies {
        policy action([:read, :touch]) { authorize_if signal_in(PathSignals, :started) }
    }
    actions {
        defaults [:read, :create]
        update :touch { require_atomic? false  change StoreSignalPath }
    }
}

fn create(resource: impl ResourceModule, action: &str, input: Map) -> Record {
    ash::create(Changeset::for_create(resource, action, input, ()), ()).unwrap()
}
fn create_post(title: &str, opts: impl Into<Opts>) -> Result<Record> {
    ash::create(Changeset::for_create(Post, "create", map! { title: title }, opts), ())
}
fn named(name: &str) -> Map {
    map! { name: name }
}
/// The values of a field in all records, sorted.
fn all(resource: impl ResourceModule, field: &str) -> Vec<Value> {
    let records = ash::read(resource, opts! { authorize: false }).unwrap();
    let mut values: Vec<Value> = records.iter().map(|record| record[field].clone()).collect();
    values.sort();
    values
}
fn sorted(mut values: Vec<Value>) -> Vec<Value> {
    values.sort();
    values
}
fn uuid() -> Value {
    ash::uuid::generate().into()
}
fn bulk(strategy: BulkStrategy) -> Opts {
    opts! { strategy: &[strategy], return_errors: true }
}
/// Emits signals from a generic action.
fn announce(
    module: SignalsRef,
    name: &'static str,
    payloads: Vec<Map>,
    opts: Opts,
) -> Result<Value> {
    let input = ActionInput::for_action(Post, "announce", (), opts).after_action(
        move |input: &ActionInput, result| {
            signals::emit_many(input, module, name, payloads.clone(), ())?;
            Ok(result)
        },
    );
    ash::run_action(input, ())
}

// ------------------------------------------------------------------------------- Definitions

#[test]
fn signals_have_a_payload_struct() {
    let payload = ash::types::TypedStructDef::of(&Signals::payload("post_created")).unwrap();
    assert_eq!(payload.name, concat!(module_path!(), "::Signals::PostCreated"));
    let id = ash::uuid::generate_v7();
    let complete = map! { signal_id: &id, post_id: uuid(), title: "hi" };
    let signal = payload.new_value(complete.clone()).unwrap();
    assert_eq!(signal.get("signal_id"), Some(&Value::from(id)));
    for missing in ["signal_id", "post_id"] {
        let mut incomplete = complete.clone();
        incomplete.remove_name(missing);
        assert!(payload.new_value(incomplete).is_err());
    }
    let phase = |name: &str| ArticleSignals::signals().signal(name).unwrap().phase;
    assert_eq!(phase("article_published"), SignalPhase::AfterAction);
    assert_eq!(phase("article_drafting"), SignalPhase::BeforeAction);
}

#[test]
fn signal_id_is_reserved() {
    let argument = ash::resource::Argument::new("signal_id", "uuid");
    let def = SignalsDef::new("ReservedSignals").signal(Signal::new("happened").argument(argument));
    let panic = catch_unwind(AssertUnwindSafe(|| def.build())).unwrap_err();
    assert!(panic.downcast_ref::<String>().unwrap().contains("`signal_id` is reserved"));
}

#[test]
fn listeners_are_found_by_signal() {
    SignalsDomain::domain();
    let listeners = |name: &str| -> Vec<(Atom, Atom)> {
        let listeners = signals::registry::listeners(Signals::signals(), name);
        listeners.iter().map(|listener| (listener.resource, listener.action)).collect()
    };
    let (comment, feed_item) = (Comment::resource().name(), FeedItem::resource().name());
    let expected = [(comment, atom!("welcome")), (feed_item, atom!("add"))];
    assert_eq!(listeners("post_created"), expected);
    assert_eq!(listeners("post_archiving"), [(feed_item, atom!("remove"))]);
}

// --------------------------------------------------------------------------------- Emitting

#[test]
fn emitting_runs_every_listener() {
    let post = create_post("Signals", ()).unwrap();
    assert_eq!(all(FeedItem, "post_id"), [post["id"].clone()]);
    assert_eq!(all(Comment, "body"), ["Welcome to Signals, from nobody".into()]);
}

#[test]
fn listeners_run_as_the_actor_of_the_emitter() {
    create_post("Signals", opts! { actor: named("zach") }).unwrap();
    assert_eq!(all(Comment, "body"), ["Welcome to Signals, from zach".into()]);
}

#[test]
fn the_emitter_can_choose_the_actor() {
    let input = map! { title: "Signals", emit_as: named("system") };
    let changeset = Changeset::for_create(Post, "create", input, opts! { actor: named("zach") });
    ash::create(changeset, ()).unwrap();
    assert_eq!(all(Comment, "body"), ["Welcome to Signals, from system".into()]);
}

#[test]
fn the_emitter_can_pass_a_scope() {
    let scope = map! { actor: named("scoped") };
    let emit = |input: Map| {
        let changeset =
            Changeset::for_create(Post, "create", input, opts! { actor: named("zach") });
        ash::create(changeset, ()).unwrap();
    };
    emit(map! { title: "Signals", emit_scope: scope.clone() });
    assert_eq!(all(Comment, "body"), ["Welcome to Signals, from scoped".into()]);
    // Other options win.
    emit(map! { title: "Options", emit_scope: scope, emit_as: named("explicit") });
    assert_eq!(all(Comment, "body")[0], "Welcome to Options, from explicit".into());
}

#[test]
fn errors_of_listeners_fail_the_action() {
    let error = create_post("fail", ()).unwrap_err();
    assert!(error.to_string().contains("feed is closed"), "{error}");
}

#[test]
fn signals_can_be_emitted_before_the_action() {
    let post = create_post("Signals", ()).unwrap();
    seen();
    ash::update(Changeset::for_update(&post, "archive", (), ()), ()).unwrap();
    assert!(matches!(&seen()[..], [Seen::Listened("remove", id)] if *id == post["id"]));
}

#[test]
fn generic_actions_can_emit_signals() {
    let post_id = uuid();
    let payload = map! { post_id: &post_id, title: "Generic" };
    let result = announce(Signals::signals(), "post_created", vec![payload], Opts::new());
    assert_eq!(result.unwrap(), Value::from("announced"));
    assert_eq!(all(FeedItem, "post_id"), [post_id]);
    assert_eq!(all(Comment, "body"), ["Welcome to Generic, from nobody".into()]);
}

#[test]
fn signals_can_only_be_emitted_in_their_phase() {
    let input =
        ActionInput::for_action(Post, "announce", (), ()).before_action(|input: ActionInput| {
            let payload = map! { post_id: uuid() };
            let module = Signals::signals();
            match signals::emit(&input, module, "post_created", payload, ()) {
                Ok(()) => input,
                Err(error) => input.add_error(error),
            }
        });
    let error = ash::run_action(input, ()).unwrap_err().to_string();
    assert!(error.contains("the action input is in `:before_action`"), "{error}");
    let changeset = Changeset::for_create(Post, "emit_in_wrong_phase", map! { title: "x" }, ());
    let error = ash::create(changeset, ()).unwrap_err().to_string();
    assert!(error.contains("can only be emitted during `:after_action`"), "{error}");
}

#[test]
fn actions_have_to_declare_what_they_emit() {
    let changeset = Changeset::for_create(NotEmitter, "create", (), ());
    let error = ash::create(changeset, ()).unwrap_err().to_string();
    assert!(error.contains("Action `:create` of"), "{error}");
    assert!(error.contains("NotEmitter does not emit `:post_created`"), "{error}");
}

#[test]
fn unknown_signals_are_errors() {
    let error = react_to_signal(Signals, "nope", map! {}, ()).unwrap_err().to_string();
    assert!(error.contains("has no signal named `:nope`"), "{error}");
}

// ------------------------------------------------------------------------------- Test helpers

fn order() -> Map {
    map! { order_id: uuid(), customer_id: uuid() }
}
fn values(maps: &[Map], field: &str) -> Vec<Value> {
    maps.iter().map(|map| map.get_atom(field).unwrap().clone()).collect()
}

#[test]
fn react_to_signal_runs_listeners_without_emitting() {
    SignalsDomain::domain();
    let order = order();
    refute_emits(OrderSignals, "order_placed", (), || {
        react_to_signal(
            OrderSignals,
            "order_placed",
            order.clone(),
            ReactOpts::new().only(LedgerEntry),
        )
    })
    .unwrap();
    let expected =
        [values(std::slice::from_ref(&order), "order_id"), values(&[order], "customer_id")];
    assert_eq!(all(LedgerEntry, "account_id"), sorted(expected.concat()));
}

#[test]
fn react_to_signal_can_choose_listeners() {
    SignalsDomain::domain();
    let orders = vec![order(), order()];
    let only = Only::Listener(LedgerEntry::resource(), atom!("record_for_customer"));
    let opts = ReactOpts::new().only(only);
    react_to_signal(OrderSignals, "order_placed", orders.clone(), opts).unwrap();
    assert_eq!(all(LedgerEntry, "account_id"), sorted(values(&orders, "customer_id")));

    let opts = ReactOpts::new().only(Post);
    let error = react_to_signal(OrderSignals, "order_placed", order(), opts).unwrap_err();
    assert!(error.to_string().contains("No listener of `:order_placed`"), "{error}");
}

#[test]
fn react_to_signal_uses_deliveries_unless_inline() {
    SignalsDomain::domain();
    let order_id = uuid();
    let payload = || map! { order_id: &order_id };
    let opts = ReactOpts::new().opts(opts! { actor: named("zach") });
    react_to_signal(DeliverySignals, "queued", payload(), opts).unwrap();
    let seen_now = seen();
    let [Seen::Delivered(signals, listeners, queue, context)] = &seen_now[..] else {
        panic!("{seen_now:?}")
    };
    assert_eq!(signals[0].get("order_id"), Some(&order_id));
    assert_eq!(listeners[0].name, "record");
    assert_eq!(*queue, Value::from("orders"));
    assert_eq!(context.actor, Some(named("zach").into()));
    // Only the other listener ran.
    assert_eq!(all(QueuedReceipt, "order_id"), std::slice::from_ref(&order_id));

    react_to_signal(DeliverySignals, "queued", payload(), ReactOpts::new().inline(true)).unwrap();
    assert!(seen().is_empty());
    assert_eq!(all(QueuedReceipt, "order_id").len(), 3);
}

fn panic_message<T>(f: impl FnOnce() -> T) -> String {
    let panic = catch_unwind(AssertUnwindSafe(f)).err().expect("it should panic");
    panic.downcast_ref::<String>().unwrap().clone()
}

#[test]
fn assertions_find_signals() {
    let (post, signal) = assert_emits(Signals, "post_created", (), || create_post("Signals", ()));
    assert_eq!(signal.get("post_id"), Some(&post.unwrap()["id"]));
    let title = |title: &str| map! { title: title };
    assert_emits(Signals, "post_created", title("Signals"), || create_post("Signals", ()))
        .0
        .unwrap();
    assert_emits(
        Signals,
        "post_created",
        |signal: &StructValue| signal.get("title").is_some_and(|t| *t == Value::from("Signals")),
        || create_post("Signals", ()),
    )
    .0
    .unwrap();

    let message = panic_message(|| {
        assert_emits(Signals, "post_created", title("Other"), || create_post("Signals", ()))
    });
    assert!(message.contains("none of the emitted :post_created signals matched"), "{message}");
    assert!(message.contains("title: \"Signals\""), "{message}");
    let message = panic_message(|| assert_emits(Signals, "post_created", (), || ()));
    assert!(message.contains("no :post_created signals were emitted"), "{message}");

    refute_emits(Signals, "post_created", (), || ());
    refute_emits(Signals, "post_created", title("Other"), || create_post("Signals", ())).unwrap();
    let message =
        panic_message(|| refute_emits(Signals, "post_created", (), || create_post("Signals", ())));
    assert!(message.contains("not to be emitted, but got"), "{message}");
}

#[test]
fn captured_signals_know_who_emitted_them() {
    let (result, emitted) = capture(|| create_post("Signals", opts! { actor: named("zach") }));
    result.unwrap();
    let metadata = &emitted[0].metadata;
    assert_eq!(metadata.get_atom("resource"), Some(&Value::from(Post::resource())));
    assert_eq!(metadata.get_atom("action"), Some(&Value::atom("create")));
    assert_eq!(metadata.get_atom("actor"), Some(&Value::from(named("zach"))));
}

#[test]
fn captured_signals_can_be_asserted() {
    let captured = capture_signals();
    captured.refute_emitted(Signals, "post_created", ());
    let message = panic_message(|| captured.assert_emitted(Signals, "post_created", ()));
    assert!(message.contains("Expected signal :post_created from"), "{message}");
    assert!(message.contains("to be emitted, but no :post_created signals were"), "{message}");

    let post = create_post("Signals", ()).unwrap();
    let pattern = map! { post_id: &post["id"] };
    let signal = captured.assert_emitted(Signals, "post_created", pattern);
    assert_eq!(signal.get("title"), Some(&"Signals".into()));
    assert_eq!(captured.named(Signals, "post_created").len(), 1);
    captured.refute_emitted(Signals, "post_created", map! { title: "Other" });
    let message = panic_message(|| {
        captured.refute_emitted(Signals, "post_created", map! { title: "Signals" })
    });
    assert!(message.contains("not to be emitted, but got"), "{message}");
}

#[test]
fn only_related_threads_are_captured() {
    let captured = capture_signals();
    std::thread::spawn(|| create_post("Elsewhere", ()).unwrap()).join().unwrap();
    captured.refute_emitted(Signals::signals(), "post_created", ());
    ash::process::spawn(&[], || create_post("From a helper", ()).unwrap()).join();
    captured.assert_emitted(Signals::signals(), "post_created", map! { title: "From a helper" });
}

// ----------------------------------------------------------------------------------- Batches

#[test]
fn bulk_actions_can_emit_signals_together() {
    let inputs = ["one", "two", "three"].map(|title| map! { title: title });
    let opts = opts! { return_records: true, return_errors: true, actor: named("zach") };
    let result = ash::bulk_create(inputs, Post, "create_in_batches", opts);
    assert!(result.is_success(), "{result:?}");
    let expected = ["one", "three", "two"].map(|title| format!("Welcome to {title}, from zach"));
    assert_eq!(all(Comment, "body"), expected.map(Value::from));
    let ids = result.records.unwrap().iter().map(|post| post["id"].clone()).collect();
    assert_eq!(all(FeedItem, "post_id"), sorted(ids));
}

#[test]
fn batch_callbacks_emit_for_single_actions() {
    let changeset = Changeset::for_create(Post, "create_in_batches", map! { title: "single" }, ());
    assert_emits(Signals, "post_created", map! { title: "single" }, || ash::create(changeset, ()))
        .0
        .unwrap();
}

#[test]
fn each_listener_handles_every_signal_first() {
    let inputs = ["one", "two"].map(|title| map! { title: title });
    ash::bulk_create(inputs, Post, "create_in_batches", opts! { sorted: true });
    let listened: Vec<(&str, String)> = seen()
        .into_iter()
        .filter_map(|seen| match seen {
            Seen::Listened(listener, title) => Some((listener, title.to_string())),
            _ => None,
        })
        .collect();
    let expected = [("welcome", "one"), ("welcome", "two"), ("add", "one"), ("add", "two")];
    assert_eq!(listened, expected.map(|(listener, title)| (listener, title.to_string())));
}

#[test]
fn an_invalid_payload_emits_nothing() {
    let payloads = vec![map! { post_id: uuid() }, map! { title: "missing post_id" }];
    refute_emits(Signals, "post_created", (), || {
        announce(Signals::signals(), "post_created", payloads, Opts::new())
    })
    .unwrap_err();
    assert!(all(FeedItem, "post_id").is_empty());
}

// ------------------------------------------------------------------------- `emit` in actions

#[test]
fn emits_are_listed() {
    let modules = Article::resource().signals_out();
    assert!(modules.contains(&ArticleSignals::signals()));
    let action = Article::resource().action("publish").unwrap();
    let description = Some("Whenever an article is published.");
    assert_eq!(action.emits[0].description.as_deref(), description);
    let mut changes = action.changes();
    let change = changes.find(|def| def.change.name() == "Ash.Resource.Change.EmitSignal");
    assert_eq!(change.unwrap().description.as_deref(), description);
}

#[test]
fn payloads_are_built_from_the_record_fields_and_values() {
    let changeset = Changeset::for_create(
        Article,
        "publish",
        map! { title: "Hi" },
        opts! { actor: named("zach") },
    );
    let expected = map! { title: "Hi", by: "zach" };
    let (article, signal) =
        assert_emits(ArticleSignals, "article_published", expected, || ash::create(changeset, ()));
    assert_eq!(signal.get("article_id"), Some(&article.unwrap()["id"]));
}

#[test]
fn values_can_come_from_the_record_before_an_update() {
    let article = create(Article, "publish", map! { title: "Old" });
    let expected = map! { article_id: &article["id"], title: "New", previous_title: "Old" };
    let changeset = Changeset::for_update(&article, "retitle", map! { title: "New" }, ());
    assert_emits(ArticleSignals, "article_published", expected, || ash::update(changeset, ()))
        .0
        .unwrap();
}

fn create_articles() {
    let inputs = ["a", "b"].map(|title| map! { title: title });
    let result = ash::bulk_create(inputs, Article, "publish", opts! { return_errors: true });
    assert!(result.is_success(), "{result:?}");
}
fn emitted_titles(f: impl FnOnce()) -> Vec<Value> {
    let ((), emitted) = capture(f);
    let of_article = emitted.iter().filter(|e| e.name == "article_published");
    sorted(of_article.map(|e| e.signal.get("title").cloned().into()).collect())
}

#[test]
fn bulk_actions_emit_once_per_record() {
    assert_eq!(emitted_titles(create_articles), ["a".into(), "b".into()]);
    let titles = emitted_titles(|| {
        let opts = bulk(BulkStrategy::Atomic);
        let result = ash::bulk_update(Article::resource(), "rename", map! { title: "c" }, opts);
        assert!(result.is_success(), "{result:?}");
    });
    assert_eq!(titles, ["c".into(), "c".into()]);
}

#[test]
fn previous_values_are_not_atomic() {
    create_articles();
    let retitle = |strategy| {
        ash::bulk_update(Article::resource(), "retitle", map! { title: "c" }, bulk(strategy))
    };
    assert!(!retitle(BulkStrategy::Atomic).is_success());
    let expected = map! { title: "c", previous_title: "a" };
    let (result, _) = assert_emits(ArticleSignals, "article_published", expected, || {
        retitle(BulkStrategy::Stream)
    });
    assert!(result.is_success(), "{result:?}");
}

#[test]
fn signals_before_the_action_read_the_changeset() {
    let expected = map! { title: "Draft" };
    assert_emits(ArticleSignals, "article_drafting", expected.clone(), || {
        create(Article, "draft", expected)
    });
}

fn committed(f: impl FnOnce()) -> usize {
    capture(f).1.iter().filter(|e| e.name == "article_committed").count()
}

#[test]
fn signals_after_the_transaction() {
    let (article, signal) = assert_emits(ArticleSignals, "article_committed", (), || {
        create(Article, "commit", map! { title: "Done" })
    });
    assert_eq!(signal.get("article_id"), Some(&article["id"]));
    let created = committed(|| {
        let inputs = ["a", "b"].map(|title| map! { title: title });
        let result = ash::bulk_create(inputs, Article, "commit", opts! { return_errors: true });
        assert!(result.is_success(), "{result:?}");
    });
    assert_eq!(created, 2);
    let destroyed = committed(|| {
        let opts = bulk(BulkStrategy::Stream);
        let result = ash::bulk_destroy(Article::resource(), "retract", (), opts);
        assert!(result.is_success(), "{result:?}");
    });
    assert_eq!(destroyed, 3);
}

#[test]
fn signals_after_the_transaction_are_not_atomic() {
    create_articles();
    let update =
        |opts| ash::bulk_update(Article::resource(), "commit_update", map! { title: "c" }, opts);
    assert!(!update(bulk(BulkStrategy::Atomic)).is_success());
    let updated = committed(|| {
        let opts = opts! {
            strategy: &[BulkStrategy::Atomic, BulkStrategy::Stream], return_errors: true
        };
        let result = update(opts);
        assert!(result.is_success(), "{result:?}");
    });
    assert_eq!(updated, 2);
}

#[test]
fn generic_actions_emit_their_arguments() {
    let input = ActionInput::for_action(Article, "request_digest", map! { topic: "rust" }, ());
    assert_emits(ArticleSignals, "digest_requested", map! { topic: "rust" }, || {
        ash::run_action(input, ())
    })
    .0
    .unwrap();
}

// ------------------------------------------------------- Create, update and destroy listeners

struct Customers {
    active: Record,
    other: Record,
    banned: Record,
    untouched: Record,
}
fn customers() -> Customers {
    let customer = |status: &str| create(Customer, "create", map! { status: status });
    let customers = Customers {
        active: customer("new"),
        other: customer("new"),
        banned: customer("banned"),
        untouched: customer("new"),
    };
    for customer in [&customers.active, &customers.other, &customers.untouched] {
        create(CartItem, "create", map! { customer_id: &customer["id"] });
    }
    customers
}
fn order_of(customer: &Record, note: &str) -> Map {
    map! { order_id: uuid(), customer_id: &customer["id"], note: note }
}
fn place_orders(orders: Vec<Map>) -> Result<Value> {
    announce(OrderSignals::signals(), "order_placed", orders, Opts::new())
}

#[test]
fn listeners_run_in_bulk() {
    let customers = customers();
    let orders: Vec<Map> = [&customers.active, &customers.other, &customers.banned]
        .map(|customer| order_of(customer, "thanks"))
        .to_vec();
    let order_ids = values(&orders, "order_id");
    place_orders(orders.clone()).unwrap();

    // Creates use the signal fields that are named like their inputs.
    assert_eq!(all(Receipt, "order_id"), sorted(order_ids.clone()));
    assert_eq!(all(Receipt, "note"), ["thanks".into(), "thanks".into(), "thanks".into()]);
    // The same action, run by two listeners with different inputs.
    let ids = [order_ids.clone(), values(&orders, "customer_id")].concat();
    assert_eq!(all(LedgerEntry, "account_id"), sorted(ids));
    // The read action of the update filters out the banned customer.
    let status = |customer: &Record| {
        ash::get(Customer, customer["id"].clone(), ()).unwrap()["status"].to_string()
    };
    assert_eq!(status(&customers.active), "ordered");
    assert_eq!(status(&customers.other), "ordered");
    assert_eq!(status(&customers.banned), "banned");
    assert_eq!(status(&customers.untouched), "new");
    // The read action of the destroy has arguments.
    assert_eq!(all(CartItem, "customer_id"), [customers.untouched["id"].clone()]);
    // A batched generic action is called once.
    let audited: Vec<Vec<Value>> = seen()
        .into_iter()
        .filter_map(|seen| match seen {
            Seen::Audited(ids) => Some(ids),
            _ => None,
        })
        .collect();
    assert_eq!(audited, [order_ids]);
}

#[test]
fn signals_may_match_no_records() {
    let customers = customers();
    place_orders(vec![order_of(&customers.banned, "")]).unwrap();
    assert_eq!(all(CartItem, "customer_id").len(), 3);
}

#[test]
fn a_failing_bulk_listener_fails_the_emit() {
    let customers = customers();
    let error = place_orders(vec![order_of(&customers.active, "fail")]).unwrap_err();
    assert!(error.to_string().contains("must not equal"), "{error}");
}

#[test]
fn queries_of_listeners() {
    let customers = customers();
    let listener = Customer::resource().signal_listener("mark_ordered").unwrap();
    let payload = ash::types::TypedStructDef::of(&OrderSignals::payload("order_placed")).unwrap();
    let signals: Vec<StructValue> = [&customers.active, &customers.banned]
        .map(|customer| {
            let id = ash::uuid::generate_v7();
            payload.new_value(order_of(customer, "").with("signal_id", id)).unwrap()
        })
        .to_vec();
    let mut queries = signals::listener_queries(listener, &signals, &Opts::new()).unwrap();
    assert_eq!(queries.len(), 1);
    let query = queries.remove(0);
    assert_eq!((query.inputs, query.signals), (map! {}, signals));
    let found = ash::read(query.query, ()).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["id"], customers.active["id"]);
}

// ------------------------------------------------------------------------- Ids and paths

#[test]
fn every_signal_has_an_id() {
    let (result, emitted) = capture(|| place_orders(vec![order(), order()]));
    result.unwrap();
    let mut ids: Vec<Value> =
        emitted.iter().map(|e| e.signal.get("signal_id").unwrap().clone()).collect();
    ids.dedup();
    assert_eq!(ids.len(), 2);
    assert!(ids.iter().all(|id| id.as_str().unwrap().as_bytes()[14] == b'7'));

    // It is only passed to listeners that map it.
    let stored: Vec<Value> =
        all(SignalLog, "source_signal_id").into_iter().filter(|id| !id.is_nil()).collect();
    assert_eq!(stored, sorted(ids));
    assert!(all(SignalLog, "signal_id").iter().all(Value::is_nil));

    let id = ash::uuid::generate_v7();
    let given = order().with("signal_id", &id);
    assert_emits(OrderSignals, "order_placed", map! { signal_id: &id }, || {
        place_orders(vec![given])
    })
    .0
    .unwrap();
}

fn started() -> SignalPathEntry {
    SignalPathEntry {
        signal_module: PathSignals::signals().name(),
        signal: atom!("started"),
        resource: Some(PathRun::resource()),
        action: Some(atom!("start")),
    }
}
fn relayed() -> SignalPathEntry {
    SignalPathEntry {
        signal: atom!("relayed"),
        resource: Some(PathRecord::resource()),
        action: Some(atom!("relay")),
        ..started()
    }
}
fn start_run(input: Map) {
    let opts = opts! { authorize: true };
    ash::create(Changeset::for_create(PathRun, "start", input, opts), ()).unwrap();
}

#[test]
fn listeners_know_what_led_to_them() {
    start_run(map! {});
    let observed = seen().into_iter().find_map(|seen| match seen {
        Seen::Observed(path) => Some(signals::load_signal_path(&path)),
        _ => None,
    });
    assert_eq!(observed, Some(vec![started()]));
    let mut paths: Vec<Vec<SignalPathEntry>> =
        all(PathRecord, "signal_path").iter().map(signals::load_signal_path).collect();
    paths.sort_by_key(Vec::len);
    assert_eq!(paths, [vec![started()], vec![started()], vec![relayed(), started()]]);
}

#[test]
fn signals_that_nobody_emitted_have_a_path() {
    SignalsDomain::domain();
    let only = Only::Listener(PathRecord::resource(), atom!("observe"));
    let opts = ReactOpts::new().only(only).opts(opts! { authorize: true });
    react_to_signal(PathSignals, "started", map! { run_id: uuid() }, opts).unwrap();
    let seen = seen();
    let [Seen::Observed(path)] = &seen[..] else { panic!("{seen:?}") };
    let expected = SignalPathEntry { resource: None, action: None, ..started() };
    assert_eq!(signals::load_signal_path(path), [expected]);
}

#[test]
fn updates_and_their_reads_know_what_led_to_them() {
    let changeset = Changeset::for_create(PathTarget, "create", (), opts! { authorize: false });
    let target = ash::create(changeset, opts! { authorize: false }).unwrap();
    start_run(map! { target_id: &target["id"] });
    let paths = all(PathTarget, "signal_path");
    assert_eq!(signals::load_signal_path(&paths[0]), [started()]);
}

#[test]
fn signal_paths_can_be_stored() {
    let path =
        vec![started(), relayed(), SignalPathEntry { resource: None, action: None, ..started() }];
    let json = serde_json::to_string(&signals::dump_signal_path(&path)).unwrap();
    let stored: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(signals::load_signal_path(&stored.into()), path);
}

#[test]
fn signal_in_only_allows_listeners() {
    let input = map! { run_id: uuid() };
    let changeset = Changeset::for_create(PathRecord, "record", input, opts! { authorize: true });
    let error = ash::create(changeset, ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden);

    // What counts is the signal that the listener received, not the ones before it.
    let path = signals::dump_signal_path(&[relayed(), started()]);
    let run = |action: &str| {
        let opts = opts! { authorize: true, context: map! { signal_path: path.clone() } };
        let changeset = Changeset::for_create(PathRecord, action, map! { run_id: uuid() }, opts);
        ash::create(changeset, ())
    };
    run("record_relayed").unwrap();
    assert_eq!(run("record").unwrap_err().class(), ErrorClass::Forbidden);
}

// ------------------------------------------------------------------------------- Deliveries

#[test]
fn deliveries_get_the_context_and_can_run_listeners_later() {
    let order_id = uuid();
    let opts = opts! {
        actor: named("zach"), context: map! { shared: map! { source: "test" } }
    };
    let payloads = vec![map! { order_id: &order_id }];
    announce(DeliverySignals::signals(), "queued", payloads, opts).unwrap();
    let seen = seen();
    let [Seen::Delivered(signals, listeners, _, context)] = &seen[..] else { panic!("{seen:?}") };
    let path = SignalPathEntry {
        signal_module: DeliverySignals::signals().name(),
        signal: atom!("queued"),
        resource: Some(Post::resource()),
        action: Some(atom!("announce")),
    };
    assert_eq!(context.signal_path, [path]);
    assert_eq!(context.signal_module.name(), DeliverySignals::signals().name());
    assert_eq!(context.signal.name, "queued");
    assert_eq!(context.resource, Some(Post::resource()));
    assert_eq!(context.action, Some(atom!("announce")));
    assert_eq!(context.source_context, map! { shared: map! { source: "test" } });
    assert_eq!(context.actor, Some(named("zach").into()));
    let opts = context.to_opts();
    assert!(opts.context.as_ref().unwrap().has_name("signal_path"));
    assert_eq!(all(QueuedReceipt, "order_id"), std::slice::from_ref(&order_id));

    let module = DeliverySignals::signals();
    let dumped = signals::dump(module, "queued", signals).unwrap();
    assert_eq!(dumped[0].field("order_id"), order_id);
    assert_eq!(signals::load(module, "queued", dumped).unwrap(), *signals);
    let listener = QueuedReceipt::resource().signal_listener("record").unwrap();
    assert_eq!(listener.action_type, Some(ActionType::Create));
    assert_eq!(listeners[0].name, listener.name);
    signals::run_listener(&listeners[0], signals, opts).unwrap();
    assert_eq!(all(QueuedReceipt, "order_id"), [order_id.clone(), order_id]);
}

#[test]
fn stored_signals_of_older_versions_can_be_loaded() {
    let module = DeliverySignals::signals();
    let id = ash::uuid::generate_v7();
    let stored = map! { ("signal_id"): &id, ("order_id"): uuid(), ("removed"): "value" };
    assert!(signals::load(module, "queued", vec![stored.into()]).is_ok());
    let stored = map! { ("signal_id"): &id, ("renamed_order_id"): uuid() };
    assert!(signals::load(module, "queued", vec![stored.into()]).is_err());
}

#[test]
fn a_delivery_can_fail_the_emit() {
    let error =
        announce(DeliverySignals::signals(), "failing", vec![map! {}], Opts::new()).unwrap_err();
    assert!(error.to_string().contains("delivery failed"), "{error}");
    let seen = seen();
    let [Seen::Delivered(signals, listeners, _, _)] = &seen[..] else { panic!("{seen:?}") };
    assert_eq!((signals.len(), listeners.len()), (1, 1));
    assert_eq!(listeners[0].name, "record_failing");
}

#[test]
fn listeners_are_found_by_name() {
    let listener = |name: &str| LedgerEntry::resource().signal_listener(name);
    let by_customer = listener("record_for_customer").unwrap();
    assert_eq!(by_customer.action, "record");
    assert_eq!(by_customer.inputs, Some(vec![(atom!("account_id"), atom!("customer_id"))]));
    // This is the name of the action.
    assert!(listener("record").is_none());
}
