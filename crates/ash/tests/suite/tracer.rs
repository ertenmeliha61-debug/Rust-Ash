//! Tests of the spans and telemetry events of actions.

use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::tracer::simple::{Simple, Span, gather_spans};
use ash::tracer::{SpanType, Tracer, TracerRef, telemetry};
use parking_lot::Mutex;
use std::sync::Arc;

mod authorization;

domain! {
    TracerDomain;
    resources { allow_unregistered? true }
}
resource! {
    Author, domain: TracerDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    calculations {
        calculate :name_length, :integer, |records, _context| {
            let length = |r: &Record| Value::from(r["name"].to_string().chars().count());
            Ok(records.iter().map(length).collect::<Vec<_>>())
        }
    }
    relationships { has_many :posts, Post, public?: true }
}
resource! {
    Post, domain: TracerDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :atomic_upgrade_update { atomic_upgrade? true }
        update :non_atomic_update { require_atomic? false  atomic_upgrade? false }
        create :invalid { validate (invalid()) }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships {
        belongs_to :author, Author, public?: true
        many_to_many :categories, Category {
            public? true
            through PostCategory
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :category_id
        }
    }
}
fn invalid() -> Arc<dyn ash::resource::validation::Validation> {
    ash::resource::validation::validation_fn(|_, _| {
        Err(AshError::invalid_attribute("title", "never valid"))
    })
}
resource! {
    PostCategory, domain: TracerDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    relationships {
        belongs_to :post, Post, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :category, Category, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    Category, domain: TracerDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}

fn tracer() -> TracerRef {
    TracerRef::new(Simple)
}
fn create(resource: impl ResourceModule, input: Map) -> Record {
    ash::create(Changeset::for_create(resource, "create", input, ()), ()).unwrap()
}
fn names(spans: &[Span]) -> Vec<&str> {
    spans.iter().map(|span| span.name.as_str()).collect()
}
fn metadata<'a>(span: &'a Span, name: &str) -> &'a Value {
    span.metadata.get_atom(name).unwrap()
}
/// The first span of a type, at any depth.
fn find<'a>(spans: &'a [Span], type_: &SpanType) -> Option<&'a Span> {
    let nested = || spans.iter().find_map(|span| find(&span.spans, type_));
    spans.iter().find(|span| span.type_ == *type_).or_else(nested)
}
/// Telemetry events of a resource while a function runs: the name, and whether there is a duration.
fn events(prefix: &[&str], resource: &'static str, f: impl FnOnce()) -> Vec<(String, bool)> {
    let events = Arc::new(Mutex::new(vec![]));
    let sink = events.clone();
    // Other tests cause events of the same resources at the same time.
    let this = std::thread::current().id();
    let id = format!("{resource} {prefix:?} {this:?}");
    telemetry::attach(&id, prefix, true, move |event, measurements, metadata| {
        let is_wanted = metadata.get_atom("resource_short_name") == Some(&Value::atom(resource));
        if is_wanted && std::thread::current().id() == this {
            assert!(measurements.has_name("system_time"));
            sink.lock().push((event.join("."), measurements.has_name("duration")));
        }
    });
    f();
    telemetry::detach(&id);
    std::mem::take(&mut *events.lock())
}

#[test]
fn reads_have_a_span() {
    ash::read(Post, opts! { tracer: tracer() }).unwrap();
    let spans = gather_spans();
    let read = find(&spans, &SpanType::Action).unwrap();
    assert_eq!(read.name, "tracer_domain:post.read");
    assert_eq!(metadata(read, "action"), &Value::atom("read"));
    assert_eq!(metadata(read, "resource"), &Post::resource().into());
}

#[test]
fn building_and_running_a_changeset_have_spans() {
    let created = events(&["ash", "tracer_domain", "create"], "post", || {
        let opts = opts! { tracer: tracer() };
        let changeset = Changeset::for_create(Post, "create", map! { title: "title" }, opts);
        ash::create(changeset, ()).unwrap();
    });
    let spans = gather_spans();
    assert_eq!(names(&spans), ["changeset:post:create", "tracer_domain:post.create"]);
    assert_eq!(spans[0].type_, SpanType::Changeset);
    assert_eq!(metadata(&spans[1], "action"), &Value::atom("create"));
    assert_eq!(metadata(&spans[1], "domain"), &TracerDomain::domain().into());
    let expected =
        [("ash.tracer_domain.create.start", false), ("ash.tracer_domain.create.stop", true)];
    assert_eq!(created, expected.map(|(name, duration)| (name.to_string(), duration)));
}

#[test]
fn loads_are_nested_in_the_read() {
    let author = create(Author, map! { name: "author" });
    let category = create(Category, map! { name: "category" });
    let post = create(Post, map! { title: "title", author_id: &author["id"] });
    create(PostCategory, map! { post_id: &post["id"], category_id: &category["id"] });
    gather_spans();

    let query = Query::new(Post).load(["author", "categories"]);
    for max_concurrency in [0, 4] {
        ash::read(query.clone(), opts! { tracer: tracer(), max_concurrency: max_concurrency })
            .unwrap();
        let spans = gather_spans();
        let read = spans.iter().find(|span| span.name == "tracer_domain:post.read").unwrap();
        let nested = names(&read.spans);
        assert!(nested.contains(&"tracer_domain:author.read"), "{nested:?}");
        assert!(nested.contains(&"tracer_domain:category.read"), "{nested:?}");
    }
}

#[test]
fn loads_have_events() {
    let author = create(Author, map! { name: "author" });
    create(Post, map! { title: "title", author_id: &author["id"] });
    let load = || {
        ash::read(Query::new(Post).load("author"), opts! { max_concurrency: 0 }).unwrap();
    };
    let expected = [("ash.tracer_domain.read.start", false), ("ash.tracer_domain.read.stop", true)];
    let expected = expected.map(|(name, duration)| (name.to_string(), duration));
    for resource in ["post", "author"] {
        assert_eq!(events(&["ash", "tracer_domain", "read"], resource, load), expected);
    }
}

#[test]
fn calculations_have_a_span() {
    create(Author, map! { name: "anc" });
    let calculated = events(&["ash", "calculation"], "author", || {
        ash::read(Query::new(Author).load("name_length"), opts! { tracer: tracer() }).unwrap();
    });
    let spans = gather_spans();
    let read = find(&spans, &SpanType::Action).unwrap();
    let calculation =
        read.spans.iter().find(|span| span.name == "author:calculation:name_length").unwrap();
    assert_eq!(metadata(calculation, "resource"), &Author::resource().into());
    assert_eq!(metadata(calculation, "resource_short_name"), &Value::atom("author"));
    assert_eq!(metadata(calculation, "calculation"), &"name_length".into());
    assert_eq!(metadata(calculation, "authorize?"), &true.into());
    assert_eq!((calculation.type_.clone(), calculation.spans.len()), (SpanType::Calculate, 0));
    let expected = [("ash.calculation.start", false), ("ash.calculation.stop", true)];
    assert_eq!(calculated, expected.map(|(name, duration)| (name.to_string(), duration)));
}

#[test]
fn returned_errors_are_reported() {
    let changeset = Changeset::for_create(Post, "invalid", (), opts! { tracer: tracer() });
    ash::create(changeset, ()).unwrap_err();
    let spans = gather_spans();
    let action = find(&spans, &SpanType::Action).unwrap();
    assert!(action.error.is_none());
    let error = action.handled_error.as_ref().unwrap();
    assert_eq!(error.class(), ErrorClass::Invalid);
}

#[test]
fn tracers_choose_the_spans_they_want() {
    /// Only traces actions.
    struct ActionTracer;
    impl Tracer for ActionTracer {
        fn trace_type(&self, type_: &SpanType) -> bool {
            *type_ == SpanType::Action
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
    let opts = opts! { tracer: TracerRef::new(ActionTracer) };
    let changeset = Changeset::for_create(Post, "create", map! { title: "title" }, opts);
    ash::create(changeset, ()).unwrap();
    assert_eq!(names(&gather_spans()), ["tracer_domain:post.create"]);
}

// ------------------------------------------------------------------------------ Bulk actions

fn create_posts(opts: Opts) {
    let inputs = ["post1", "post2"].map(|title| map! { title: title });
    let result = ash::bulk_create(inputs, Post, "create", opts.return_errors(true));
    assert!(result.is_success(), "{result:?}");
}
fn traced() -> Opts {
    opts! {
        tracer: tracer(), strategy: &[BulkStrategy::Stream], batch_size: 2, return_errors: true
    }
}
fn assert_bulk_span(type_: SpanType, action: &str) {
    let spans = gather_spans();
    let bulk: Vec<&Span> = spans.iter().filter(|span| span.type_ == type_).collect();
    assert_eq!(bulk.len(), 1, "{:?}", names(&spans));
    assert_eq!(bulk[0].name, format!("tracer_domain:post.{action}"));
    assert_eq!(metadata(bulk[0], "action"), &Value::atom(action));
    assert_eq!(metadata(bulk[0], "resource"), &Post::resource().into());
    assert!(find(&bulk[0].spans, &SpanType::BulkBatch).is_some());
}
fn assert_events(type_: &str, f: impl FnOnce()) {
    let events = events(&["ash", "tracer_domain", type_], "post", f);
    let name = |suffix: &str| format!("ash.tracer_domain.{type_}.{suffix}");
    // Records that have to be read first run as a nested bulk action.
    assert_eq!(events.first(), Some(&(name("start"), false)));
    assert_eq!(events.last(), Some(&(name("stop"), true)));
}

#[test]
fn bulk_creates_have_spans_and_events() {
    assert_events("bulk_create", || create_posts(opts! { tracer: tracer(), batch_size: 2 }));
    assert_bulk_span(SpanType::BulkCreate, "create");
}

#[test]
fn bulk_updates_have_spans_and_events() {
    create_posts(Opts::new());
    assert_events("bulk_update", || {
        let result = ash::bulk_update(Post::resource(), "update", map! { title: "x" }, traced());
        assert!(result.is_success(), "{result:?}");
    });
    assert_bulk_span(SpanType::BulkUpdate, "update");
}

#[test]
fn bulk_destroys_have_spans_and_events() {
    create_posts(Opts::new());
    assert_events("bulk_destroy", || {
        let result = ash::bulk_destroy(Post::resource(), "destroy", (), traced());
        assert!(result.is_success(), "{result:?}");
    });
    assert_bulk_span(SpanType::BulkDestroy, "destroy");
}

#[test]
fn single_updates_have_the_span_of_a_single_action() {
    let post = create(Post, map! { title: "original" });
    // One of them is upgraded, and runs as an atomic bulk update.
    for action in ["atomic_upgrade_update", "non_atomic_update"] {
        let input = map! { title: "updated" };
        let changeset = Changeset::for_update(&post, action, input, opts! { tracer: tracer() });
        ash::update(changeset, opts! { tracer: tracer(), authorize: false }).unwrap();
        let spans = gather_spans();
        assert!(find(&spans, &SpanType::Action).is_some(), "{:?}", names(&spans));
        assert!(find(&spans, &SpanType::BulkUpdate).is_none(), "{:?}", names(&spans));
    }
}
