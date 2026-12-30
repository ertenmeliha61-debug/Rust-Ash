//! Spans and events of authorization.

use super::{create, metadata, names, tracer};
use crate::support::{see, seen};
use ash::policy::{Check, CheckOutcome, PolicyState, SimpleCheck};
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use ash::tracer::simple::{Simple, Span, gather_spans};
use ash::tracer::{SpanType, Tracer, TracerRef, telemetry};
use ash::{CalculationContext, atom};
use parking_lot::Mutex;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

struct IsAllowed;
impl Check for IsAllowed {
    fn describe(&self) -> String {
        "record is allowed".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn check(
        &self,
        _: &Value,
        records: Vec<Record>,
        _: &Map,
        _: &PolicyState,
    ) -> Result<Vec<Record>> {
        Ok(records.into_iter().filter(|record| record["allowed"] == true.into()).collect())
    }
}
struct Panics;
impl SimpleCheck for Panics {
    fn describe(&self) -> String {
        "panics".into()
    }
    fn matches(&self, _: &Value, _: &PolicyState) -> Result<bool> {
        panic!("authorization failed")
    }
}
/// Remembers when it is expanded for a query.
struct ObservedExpression;
impl Calculation for ObservedExpression {
    fn has_expression(&self) -> bool {
        true
    }
    fn expression(&self, context: &CalculationContext) -> Expr {
        if context.source_context.has_name("observed") {
            see("expand");
        }
        expr!(allowed)
    }
}
domain! {
    GuardedDomain, name: "GuardedDomain";
    resources { resource GuardedAuthor  resource GuardedPost }
}
resource! {
    GuardedAuthor, domain: GuardedDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
    policies { policy always() { authorize_if always() } }
}
resource! {
    GuardedPost, domain: GuardedDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :allowed, :boolean, default: true, public?: true
    }
    relationships { belongs_to :author, GuardedAuthor { public? true  attribute_writable? true } }
    actions {
        defaults [:read, :destroy, create: [:allowed, :author_id], update: :*]
        read :runtime
        read :raising
        read :denied
    }
    calculations { calculate :expanded_allowed, :boolean, ObservedExpression }
    policies {
        policy action(:runtime) { access_type :runtime  authorize_if IsAllowed }
        policy action(:raising) { authorize_if Panics }
        policy action(:denied) { authorize_if never() }
        policy action([:read, :create, :update, :destroy]) { authorize_if always() }
    }
}

/// Which spans a [`Selective`] tracer wants.
type Wanted = fn(&SpanType) -> bool;
/// Gives some of the spans to [`Simple`], and remembers when they start and stop.
struct Selective(Wanted);
impl Tracer for Selective {
    fn trace_type(&self, type_: &SpanType) -> bool {
        (self.0)(type_)
    }
    fn start_span(&self, type_: &SpanType, name: &str) {
        see("start");
        Simple.start_span(type_, name);
    }
    fn stop_span(&self) {
        Simple.stop_span();
        see("stop");
    }
    fn set_metadata(&self, type_: &SpanType, metadata: &Map) {
        Simple.set_metadata(type_, metadata);
    }
    fn get_span_context(&self) -> Value {
        Simple.get_span_context()
    }
    fn set_span_context(&self, context: Value) {
        Simple.set_span_context(context);
    }
}
fn phase(name: &'static str) -> SpanType {
    SpanType::Authorization(Atom::new(name))
}
fn is_authorization(type_: &SpanType) -> bool {
    matches!(type_, SpanType::Authorization(_))
}
/// The spans of authorization at any depth.
fn authorization_spans(spans: &[Span]) -> Vec<&Span> {
    let nested = spans.iter().flat_map(|span| {
        let own = is_authorization(&span.type_).then_some(span);
        own.into_iter().chain(authorization_spans(&span.spans))
    });
    nested.collect()
}
/// The events of authorization in this thread while a function runs, without their prefix.
fn events<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    let events = Arc::new(Mutex::new(vec![]));
    let sink = events.clone();
    let this = std::thread::current().id();
    let id = format!("authorization {this:?}");
    telemetry::attach(&id, &["ash", "authorization"], true, move |event, measured, metadata| {
        if std::thread::current().id() == this {
            assert_eq!(metadata["phase"], Value::atom(&event[2]));
            assert_eq!(measured.has_name("duration"), event[3] == "stop");
            sink.lock().push(event[2..].join("."));
        }
    });
    let result = f();
    telemetry::detach(&id);
    let events = std::mem::take(&mut *events.lock());
    (result, events)
}
fn create_post(input: Map) -> Record {
    create(GuardedPost, input)
}
fn read(query: Query, tracer: TracerRef) -> Vec<Value> {
    let records = ash::read(query, opts! { authorize: true, tracer: tracer }).unwrap();
    records.iter().map(|record| record["id"].clone()).collect()
}
fn runtime() -> Query {
    Query::new(GuardedPost).for_read("runtime", (), ())
}

#[test]
fn the_phases_are_inside_of_the_action() {
    let (_, events) = events(|| read(Query::new(GuardedPost), tracer()));
    let spans = gather_spans();
    let action = spans.iter().find(|span| span.type_ == SpanType::Action).unwrap();
    for name in ["run_checks", "authorize_related"] {
        let span = action.spans.iter().find(|span| span.type_ == phase(name));
        let span = span.unwrap_or_else(|| panic!("{name}: {:?}", names(&action.spans)));
        assert_eq!(span.name, format!("guarded_domain:guarded_post.read authorization:{name}"));
        assert_eq!(span.parent_id.as_ref(), Some(&action.id));
        let expected = map! {
            domain: GuardedDomain::domain(),
            resource: GuardedPost::resource(),
            resource_short_name: atom!("guarded_post"),
            action: atom!("read"),
            phase: Atom::new(name),
        };
        assert_eq!(span.metadata, expected);
        for event in ["start", "stop"] {
            assert!(events.contains(&format!("{name}.{event}")), "{events:?}");
        }
    }
}

#[test]
fn filters_are_expanded_outside_of_related_authorization() {
    let related = Selective(|type_| *type_ == phase("authorize_related"));
    seen();
    let query = Query::new(GuardedPost).filter(expr!(expanded_allowed == true));
    let this = std::thread::current().id();
    telemetry::attach("boundary", &["ash", "authorization", "authorize_related"], true, {
        move |event, _, _| {
            if std::thread::current().id() == this {
                see(format!("event {}", event[3]));
            }
        }
    });
    read(query.set_context(map! { observed: true }), TracerRef::new(related));
    telemetry::detach("boundary");
    // Only looking for the relationships in the filter is a part of the authorization.
    let related = ["start", "event start", "expand", "event stop", "stop"];
    let expected = [&["expand", "expand"], &related[..], &["expand", "expand"]].concat();
    assert_eq!(seen(), expected);
}

#[test]
fn related_paths_are_one_span() {
    let author = create(GuardedAuthor, map! { name: "visible" });
    let post = create_post(map! { author_id: &author["id"] });
    gather_spans();
    let query = Query::new(GuardedPost).filter(expr!(author.name == "visible"));
    assert_eq!(read(query, tracer()), [post["id"].clone()]);
    let spans = gather_spans();
    let action = spans.iter().find(|span| span.type_ == SpanType::Action).unwrap();
    let is_related = |span: &&&Span| span.type_ == phase("authorize_related");
    let related: Vec<&Span> = action.spans.iter().collect();
    let related: Vec<&&Span> = related.iter().filter(is_related).collect();
    assert_eq!(related.len(), 1);
    assert!(!authorization_spans(&related[0].spans).iter().any(|span| is_related(&span)));
}

#[test]
fn checks_on_records_are_a_phase() {
    let allowed = create_post(map! { allowed: true });
    create_post(map! { allowed: false });
    assert_eq!(read(runtime(), tracer()), [allowed["id"].clone()]);
    let spans = gather_spans();
    let phases: Vec<&SpanType> = authorization_spans(&spans).iter().map(|s| &s.type_).collect();
    assert!(phases.contains(&&phase("runtime_check")), "{phases:?}");

    // A tracer can select one of the phases. The events do not depend on it.
    let related = Selective(|type_| *type_ == phase("authorize_related"));
    let (found, events) = events(|| read(runtime(), TracerRef::new(related)));
    assert_eq!(found, [allowed["id"].clone()]);
    let spans = gather_spans();
    assert_eq!(spans.len(), 1);
    assert_eq!(metadata(&spans[0], "phase"), &Value::atom("authorize_related"));
    for phase in ["run_checks", "authorize_related", "runtime_check"] {
        for event in ["start", "stop"] {
            assert!(events.contains(&format!("{phase}.{event}")), "{events:?}");
        }
    }
}

#[test]
fn questions_are_traced() {
    let query = Query::new(GuardedPost).for_read("read", (), opts! { tracer: tracer() });
    gather_spans();
    assert!(ash::can(query, (), ()).unwrap());
    let spans = gather_spans();
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].type_, phase("run_checks"));
    assert_eq!(metadata(&spans[0], "phase"), &Value::atom("run_checks"));

    let post = create_post(map! {});
    let denied = opts! { data: vec![post] };
    let (can, seen) = events(|| ash::can((GuardedPost, "denied"), (), denied).unwrap());
    assert!(!can);
    assert_eq!(seen[..1], ["run_checks.start"]);
    assert_eq!(seen[seen.len() - 1..], ["run_checks.stop"]);

    let without = TracerRef::new(Selective(|type_| !is_authorization(type_)));
    gather_spans();
    let (can, seen) =
        events(|| ash::can((GuardedPost, "read"), (), opts! { tracer: without }).unwrap());
    assert!(can && seen.contains(&"run_checks.stop".into()));
    assert!(gather_spans().is_empty());
}

#[test]
fn panicking_checks_end_the_span() {
    let ask = |action: &'static str| {
        let ask = || ash::can((GuardedPost, action), (), opts! { tracer: tracer() });
        catch_unwind(AssertUnwindSafe(ask))
    };
    gather_spans();
    let (result, events) = events(|| ask("raising"));
    let error = result.unwrap_err();
    assert_eq!(error.downcast_ref::<&str>(), Some(&"authorization failed"));
    let spans = gather_spans();
    assert_eq!(spans.len(), 1);
    let error = spans[0].error.as_ref().unwrap();
    assert!(error.to_string().contains("authorization failed"), "{error}");
    assert_eq!(events.last().unwrap(), "run_checks.stop");

    assert!(ask("read").unwrap().unwrap());
    let spans = gather_spans();
    assert_eq!((spans.len(), &spans[0].parent_id), (1, &None));
}

#[test]
fn nothing_is_traced_without_authorization() {
    let opts = opts! { authorize: false, tracer: tracer() };
    let (records, events) = events(|| ash::read(GuardedPost, opts).unwrap());
    assert!(records.is_empty() && events.is_empty());
    assert!(authorization_spans(&gather_spans()).is_empty());
}

#[test]
fn tracers_without_fields_are_the_same() {
    assert_eq!(tracer(), tracer());
    let selective = || TracerRef::new(Selective(is_authorization));
    assert!(selective() != selective() && selective() != tracer());
    let one = selective();
    assert_eq!(one.clone(), one);
    // One of them comes from the query, the other one from the options.
    let query = Query::new(GuardedPost).for_read("read", (), opts! { tracer: tracer() });
    gather_spans();
    ash::can(query, (), opts! { tracer: tracer() }).unwrap();
    assert_eq!(gather_spans().len(), 1);
}
