//! `documentation/topics/advanced/monitoring.md`

use super::*;
use ash::notifier::{Notification, Notifier};
use ash::policy::PolicyAuthorizer;
use ash::resource::BulkStrategy;
use ash::resource::change::Change;
use ash::tracer::simple::{Simple, Span, gather_spans};
use ash::tracer::{self, SpanType, Tracer, TracerRef, telemetry};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::sync::Arc;

struct Quiet;
impl Notifier for Quiet {
    fn notify(&self, _: &Notification) {}
}
/// Its hook is traced under a name of its own.
struct CustomChange;
impl Change for CustomChange {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let tracers = context.tracer.clone();
        changeset.before_action(move |changeset| {
            let custom = SpanType::Custom("custom".into());
            let metadata = || map! { title: changeset.get_attribute("title") };
            let logic = || {
                // optionally set some more metadata
                tracer::set_metadata(&tracers, &custom, || map! { more: true });
                changeset.clone()
            };
            // will get `start` and `stop` suffixed events emitted
            let traced = || telemetry::span(&["guides", "custom", "event"], metadata, logic);
            tracer::span(&tracers, custom.clone(), || "custom name".into(), metadata, traced)
        })
    }
}

domain! {
    pub Monitored;
    domain { short_name :watched }
    resources { resource Post }
}
resource! {
    pub Post, domain: Monitored, data_layer: Ets, authorizers: [PolicyAuthorizer],
        notifiers: [Quiet];
    ets { private? true  transaction_group :guides_monitoring }
    resource { short_name :article }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :public, :boolean, default: true
    }
    calculations {
        calculate :shout, :string, |posts, _| {
            Ok(posts.iter().map(|p| Value::from(format!("{}!", p["title"]))).collect::<Vec<_>>())
        }
    }
    relationships { belongs_to :original, Post { public? true } }
    actions {
        default_accept :*
        defaults [:destroy, update: :*]
        read :read {
            primary? true
            prepare build(sort: [:title])
            pagination keyset?: true, required?: false
        }
        create :create {
            primary? true
            validate present(:title)
            change after_action(|_, record, _| Ok(record))
            change after_transaction(|_, result, _| result)
        }
        create :in_steps { change CustomChange }
        action :ping, :string { run |_, _| Ok("pong") }
    }
    policies {
        policy action_type(:read) { authorize_if expr(public == true) }
        policy action_type([:create, :update, :destroy, :action]) { authorize_if always() }
    }
}

type Events = BTreeMap<String, Map>;
/// The events of this thread, without `start` and `stop`, with their metadata.
fn events(name: &'static str, prefix: &[&str], f: impl FnOnce()) -> Events {
    let events: Arc<Mutex<Events>> = Arc::default();
    let sink = events.clone();
    let this = std::thread::current().id();
    telemetry::attach(name, prefix, true, move |event, measurements, metadata| {
        if std::thread::current().id() != this {
            return;
        }
        let (suffix, event) = event.split_last().unwrap();
        assert!(measurements.has_name("system_time"));
        assert_eq!(measurements.has_name("duration"), suffix == "stop", "{event:?} {suffix}");
        sink.lock().insert(event.join("."), metadata.clone());
    });
    f();
    telemetry::detach(name);
    std::mem::take(&mut *events.lock())
}
fn all_types<'a>(spans: &'a [Span], out: &mut Vec<&'a Span>) {
    for span in spans {
        out.push(span);
        all_types(&span.spans, out);
    }
}

/// Uses every kind of action.
fn use_everything(opts: impl Fn() -> Opts) {
    let post = ash::create_input(Post, map! { title: "a" }, opts()).unwrap();
    ash::update_input(&post, map! { title: "b" }, opts()).unwrap();
    ash::read(Query::new(Post::resource()).load(["shout", "original"]), opts()).unwrap();
    ash::run_action(ActionInput::for_action(Post, "ping", (), opts()), ()).unwrap();
    ash::destroy(&post, opts()).unwrap();
    let inputs = ["a", "b"].map(|title| map! { title: title });
    assert!(ash::bulk_create(inputs, Post, "create", opts()).is_success());
    let opts = || opts().strategy(&[BulkStrategy::Stream]).return_errors(true);
    let result = ash::bulk_update(Post, "update", map! { title: "c" }, opts());
    assert!(result.is_success(), "{result:?}");
    assert!(ash::bulk_destroy(Post, "destroy", (), opts()).is_success());
}

#[test]
fn telemetry_events() {
    let events = events("guides all", &["ash"], || use_everything(|| opts! { max_concurrency: 0 }));
    let kinds = [
        "create",
        "update",
        "read",
        "destroy",
        "action",
        "bulk_create",
        "bulk_update",
        "bulk_destroy",
    ];
    let of_actions = kinds.map(|kind| (format!("ash.watched.{kind}"), "action"));
    let of_parts = [
        ("ash.changeset", "resource_short_name"),
        ("ash.query", "resource_short_name"),
        ("ash.validation", "validation"),
        ("ash.change", "change"),
        ("ash.calculation", "calculation"),
        ("ash.after_action", "resource_short_name"),
        ("ash.after_transaction", "resource_short_name"),
        ("ash.preparation", "preparation"),
        ("ash.notifier", "notifier"),
        ("ash.authorization.run_checks", "phase"),
    ];
    let of_parts = of_parts.map(|(event, key)| (event.to_owned(), key));
    for (event, key) in of_actions.into_iter().chain(of_parts) {
        let metadata = events.get(&event).unwrap_or_else(|| panic!("{event} in {events:?}"));
        assert_eq!(
            metadata.get_atom("resource_short_name"),
            Some(&atom!("article").into()),
            "{event}"
        );
        assert!(
            metadata.get_atom(key).is_some_and(|v| !v.is_nil()),
            "{key} of {event}: {metadata:?}"
        );
    }
    let checks = &events["ash.authorization.run_checks"];
    for key in ["domain", "resource", "resource_short_name", "action", "phase"] {
        assert!(checks.has_name(key), "{checks:?}");
    }
    assert_eq!(checks.get_atom("phase"), Some(&atom!("run_checks").into()));
}

#[test]
fn trace_types() {
    use SpanType::*;
    use_everything(|| opts! { tracer: TracerRef::new(Simple), max_concurrency: 0 });
    let spans = gather_spans();
    let mut found = vec![];
    all_types(&spans, &mut found);
    for type_ in [
        Authorization("run_checks".into()),
        Action,
        BulkCreate,
        BulkUpdate,
        BulkDestroy,
        BulkBatch,
        Changeset,
        Query,
        Validation,
        Change,
        Calculate,
        AfterTransaction,
        AfterAction,
        Notifier,
        Preparation,
    ] {
        assert!(found.iter().any(|span| span.type_ == type_), "{type_:?}");
    }
    let names: Vec<&str> = found.iter().map(|span| span.name.as_str()).collect();
    for name in ["watched:article.create", "changeset:article:create", "query:article:read"] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
}

#[test]
fn a_tracer_for_building_or_only_for_running() {
    let types = || gather_spans().into_iter().map(|span| span.type_).collect::<Vec<_>>();
    let tracer = || opts! { tracer: TracerRef::new(Simple) };
    // It is carried over to the action, and only reported to once.
    let changeset = |opts| Changeset::for_create(Post, "create", map! { title: "a" }, opts);
    ash::create(changeset(tracer()), ()).unwrap();
    assert_eq!(types(), [SpanType::Changeset, SpanType::Action]);
    ash::create(changeset(tracer()), tracer()).unwrap();
    assert_eq!(types(), [SpanType::Changeset, SpanType::Action]);
    ash::create(changeset(Opts::new()), tracer()).unwrap();
    assert_eq!(types(), [SpanType::Action]);
}

#[test]
fn spans_and_events_of_your_own() {
    let create = || {
        let opts = opts! { tracer: TracerRef::new(Simple), action: "in_steps" };
        ash::create_input(Post, map! { title: "a" }, opts).unwrap();
        // Works without a tracer as well
        ash::create_input(Post, map! { title: "a" }, opts! { action: "in_steps" }).unwrap();
    };
    let events = events("guides custom", &["guides", "custom"], create);
    assert_eq!(events["guides.custom.event"], map! { title: "a" });
    let spans = gather_spans();
    let mut found = vec![];
    all_types(&spans, &mut found);
    let custom = found.iter().find(|span| span.name == "custom name").unwrap();
    assert_eq!(custom.metadata, map! { title: "a", more: true });
    let hook = found.iter().find(|span| span.type_ == SpanType::BeforeAction).unwrap();
    assert_eq!(hook.spans[0].id, custom.id);
}

mod names {
    use super::*;

    domain! {
        pub Named;
        execution { trace_name "blog" }
        resources { resource Post  resource Renamed }
    }
    resource! {
        pub Post, domain: Named, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read] }
        attributes { uuid_primary_key :id }
    }
    resource! {
        pub Renamed, domain: Named, data_layer: Ets;
        ets { private? true }
        resource { trace_name "entry" }
        actions { defaults [:read] }
        attributes { uuid_primary_key :id }
    }

    #[test]
    fn can_be_customized() {
        for (resource, name) in
            [(Post::resource(), "blog:post.read"), (Renamed::resource(), "blog:entry.read")]
        {
            ash::read(resource, opts! { tracer: TracerRef::new(Simple) }).unwrap();
            let spans = gather_spans();
            let action = spans.iter().find(|span| span.type_ == SpanType::Action).unwrap();
            assert_eq!(action.name, name);
        }
    }
}

/// A tracer that only wants some of the spans, like one for OpenTelemetry would.
struct Selective;
impl Tracer for Selective {
    fn trace_type(&self, type_: &SpanType) -> bool {
        match type_ {
            SpanType::Custom(_) | SpanType::Action => true,
            SpanType::Authorization(operation) => *operation == "authorize_related",
            _ => false,
        }
    }
    fn start_span(&self, type_: &SpanType, name: &str) {
        Simple.start_span(type_, name)
    }
    fn stop_span(&self) {
        Simple.stop_span()
    }
    fn get_span_context(&self) -> Value {
        Simple.get_span_context()
    }
    fn set_span_context(&self, context: Value) {
        Simple.set_span_context(context)
    }
}

#[test]
fn choosing_spans() {
    let opts = opts! { tracer: TracerRef::new(Selective) };
    ash::read(Query::new(Post::resource()).load("original"), opts).unwrap();
    let spans = gather_spans();
    let mut found = vec![];
    all_types(&spans, &mut found);
    let related = SpanType::Authorization("authorize_related".into());
    assert!(found.iter().any(|span| span.type_ == related));
    assert!(found.iter().all(|span| span.type_ == related || span.type_ == SpanType::Action));
}

#[test]
fn spans_of_other_threads_belong_to_the_trace() {
    let tracers = [TracerRef::new(Simple)];
    let custom = |name: &'static str| (SpanType::Custom("custom".into()), move || name.to_owned());
    let (type_, name) = custom("outer");
    tracer::span(&tracers, type_, name, Map::new, || {
        let context = tracers[0].get_span_context();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                tracers[0].set_span_context(context);
                let (type_, name) = custom("inner");
                tracer::span(&tracers, type_, name, Map::new, || ());
            });
        });
    });
    let spans = gather_spans();
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].spans[0].name, "inner");
}
