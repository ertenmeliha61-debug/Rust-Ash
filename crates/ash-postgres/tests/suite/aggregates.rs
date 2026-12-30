//! Aggregates over relationships: where they can be used, for whom, and what is refused. That the
//! values are the same as in memory is covered by the tests in `parity`.

use crate::support::*;
use ash::expr::{Ref, RefField};
use ash::prelude::*;
use ash::query::{Aggregate, AggregateOpts};
use ash::resource::manual::{ManualRelationshipContext, RelatedRecords};
use ash::resource::{AggregateKind, CustomAggregate};
use ash::value::Duration;
use ash_postgres::Postgres;
use std::sync::Arc;

domain! { pub Work; resources { allow_unregistered? true } }

/// All tasks of all projects.
fn by_hand(projects: &[Record], context: &ManualRelationshipContext) -> Result<RelatedRecords> {
    let all = ash::read(context.query.resource, opts! { authorize: false })?.into_records();
    let related = |project: &Record| -> Vec<Record> {
        all.iter().filter(|task| task["project_id"] == project["id"]).cloned().collect()
    };
    Ok(projects.iter().map(related).collect::<Vec<_>>().into())
}
struct Joined;
impl CustomAggregate for Joined {
    fn describe(&self) -> String {
        "Joined".into()
    }
    fn aggregate(&self, values: &[Value]) -> Result<Value> {
        let mut texts: Vec<String> = values.iter().map(Value::to_string).collect();
        texts.sort();
        Ok(texts.join("+").into())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

resource! {
    pub Project, domain: Work, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    postgres { table "aggregates_projects" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :total, :integer, public?: true
    }
    relationships {
        has_many :tasks, Task, public?: true
        has_many :first_tasks, Task { public? true  sort [size: :asc]  limit 2 }
        has_many :by_hand, Task { public? true  manual by_hand }
        has_many :modified, Task { public? true  read_action :modified }
        has_many :notes, Notes, public?: true
    }
    aggregates {
        count :task_count, :tasks, public?: true
        count :all_task_count, :tasks, public?: true, authorize?: false
        sum :size, :tasks, :size { public? true  default 0 }
        custom :names, :tasks, :string { public? true  implementation Joined  field :name }
    }
    calculations { calculate :is_big, :boolean, expr(task_count > 2) { public? true } }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        update :count_tasks { accept []  change atomic_update(:total, expr(all_task_count)) }
        read :busy
    }
    policies {
        policy action(:busy) { authorize_if expr(all_task_count > 1) }
        policy action([:read, :create, :update, :destroy, :count_tasks]) { authorize_if always() }
    }
}
resource! {
    pub Task, domain: Work, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    postgres { table "aggregates_tasks" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :size, :integer, public?: true
        attribute :owner, :string, public?: true
        attribute :time, :duration, public?: true
        attribute :tags, {:array, :string}, public?: true
    }
    relationships { belongs_to :project, Project, public?: true, attribute_public?: true }
    actions {
        defaults [:read, create: :*]
        read :modified {
            modify_query |query, data_layer_query| {
                let filter = ash::Filter::parse(query.resource, expr!(size > 1))?;
                ash::data_layer::filter(data_layer_query, Some(&filter), query.resource)
                    .map_err(|error| error.error)
            }
        }
    }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type(:read) { authorize_if expr(owner == ^actor(:name)) }
    }
}
resource! {
    pub Notes, domain: Work, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :project, Project, public?: true, attribute_public?: true }
    actions { defaults [:read, create: :*] }
}

/// Every test has projects with names of its own.
fn start() -> bool {
    static STARTED: std::sync::Once = std::sync::Once::new();
    if !crate::support::start() {
        return false;
    }
    STARTED.call_once(|| {
        create_table(Project);
        create_table(Task);
    });
    true
}
fn trusted() -> Opts {
    opts! { authorize: false }
}
fn as_(name: &str) -> Opts {
    opts! { authorize: true, actor: map! { name: name } }
}
/// A project with tasks: their owner and size.
fn project(name: &str, tasks: &[(&str, i32)]) -> Record {
    let project = ash::create_input(Project, map! { name: name }, trusted()).unwrap();
    for (owner, size) in tasks {
        let input = map! {
            name: format!("{owner} {size}"), owner: *owner, size: *size, tags: ["a"],
            project_id: project["id"].clone(), time: Duration::of(i64::from(*size), "day").unwrap(),
        };
        ash::create_input(Task, input, trusted()).unwrap();
    }
    project
}
/// The projects of a test.
fn projects(prefix: &str) -> Query {
    Query::new(Project).filter(expr!(string_starts_with(name, ^prefix))).sort("name")
}
fn names(query: Query, opts: Opts) -> Result<Vec<String>> {
    let records = ash::read(query, opts)?.into_records();
    Ok(records.iter().map(|record| record.value("name").to_string()).collect())
}
fn loaded(query: Query, field: &str, opts: Opts) -> Vec<Value> {
    let records = ash::read(query.load(field), opts).unwrap().into_records();
    records.iter().map(|record| record.value(field)).collect()
}

/// An aggregate counts the records that loading the relationship for the same actor shows.
#[test]
fn aggregates_are_about_the_records_that_the_actor_may_see() {
    if !start() {
        return;
    }
    project("actor a", &[("ada", 1), ("ada", 2), ("ada", 3), ("bob", 10)]);
    project("actor b", &[("bob", 5), ("bob", 6)]);
    project("actor c", &[]);
    for (opts, counts, sizes, all) in [
        (as_("ada"), [3, 0, 0], [6, 0, 0], [4, 2, 0]),
        (as_("bob"), [1, 2, 0], [10, 11, 0], [4, 2, 0]),
        (as_("eve"), [0, 0, 0], [0, 0, 0], [4, 2, 0]),
        (trusted(), [4, 2, 0], [16, 11, 0], [4, 2, 0]),
    ] {
        let query = || projects("actor");
        let counts = counts.map(Value::from);
        assert_eq!(loaded(query(), "task_count", opts.clone()), counts);
        assert_eq!(loaded(query(), "size", opts.clone()), sizes.map(Value::from));
        assert_eq!(loaded(query(), "all_task_count", opts.clone()), all.map(Value::from));
        let records = ash::read(query().load("tasks"), opts.clone()).unwrap().into_records();
        let visible = records.iter().map(|record| Value::from(record.related_list("tasks").len()));
        assert_eq!(visible.collect::<Vec<_>>(), counts);
        // The same in filters, calculations and sorts, also when they come from input.
        let big: Vec<Value> = counts.iter().map(|count| (*count > 2.into()).into()).collect();
        assert_eq!(loaded(query(), "is_big", opts.clone()), big);
        let expected: Vec<String> = ["actor a", "actor b", "actor c"]
            .into_iter()
            .zip(&counts)
            .filter(|(_, count)| **count > 0.into())
            .map(|(name, _)| name.to_owned())
            .collect();
        let filter = map! { task_count: map! { greater_than: 0 } };
        assert_eq!(names(query().filter(expr!(task_count > 0)), opts.clone()).unwrap(), expected);
        assert_eq!(names(query().filter_input(filter), opts.clone()).unwrap(), expected);
        let unsorted = query().unset(&[ash::query::QueryPart::Sort]);
        let sorted = names(unsorted.sort_input("-task_count,name"), opts).unwrap();
        let mut by_count: Vec<(Value, &str)> =
            counts.iter().cloned().zip(["actor a", "actor b", "actor c"]).collect();
        by_count.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        assert_eq!(sorted, by_count.into_iter().map(|(_, name)| name).collect::<Vec<_>>());
    }
}

#[test]
fn policies_can_use_aggregates() {
    if !start() {
        return;
    }
    project("policy a", &[("ada", 1), ("bob", 2)]);
    project("policy b", &[("ada", 1)]);
    let busy = |opts: Opts| names(projects("policy").for_read("busy", (), opts), Opts::new());
    assert_eq!(busy(as_("ada")).unwrap(), ["policy a"]);
    assert_eq!(ash::count(projects("policy").for_read("busy", (), as_("ada")), ()).unwrap(), 1);
}

#[test]
fn writes_can_use_aggregates() {
    if !start() {
        return;
    }
    let first = project("write a", &[("ada", 1), ("ada", 2)]);
    project("write b", &[("ada", 7)]);
    project("write c", &[]);
    let options = || trusted().return_records(true).return_errors(true);
    let counted = Changeset::for_update(&first, "count_tasks", (), trusted());
    assert_eq!(ash::update(counted, ()).unwrap()["total"], 2.into());
    let result = ash::bulk_update(projects("write"), "count_tasks", (), options());
    assert_eq!(result.records.map(|records| records.len()), Some(3), "{:?}", result.errors);
    assert_eq!(loaded(projects("write"), "total", trusted()), [2, 1, 0].map(Value::from));
    let empty = projects("write").filter(expr!(task_count == 0));
    let result = ash::bulk_destroy(empty, "destroy", (), options());
    assert_eq!(result.records.map(|records| records.len()), Some(1), "{:?}", result.errors);
    assert_eq!(names(projects("write"), trusted()).unwrap(), ["write a", "write b"]);
}

/// An aggregate of the tasks that was not defined.
fn aggregate(kind: AggregateKind, path: &str, opts: AggregateOpts) -> Aggregate {
    Aggregate::new(Project.into(), "value", kind, vec![Atom::new(path)], opts).unwrap()
}
/// Loads an aggregate of the first project of a test, and uses it in a filter and a sort.
#[track_caller]
fn only_in_memory(prefix: &str, aggregate: Aggregate, expected: impl Into<Value>, reason: &str) {
    let query = projects(prefix).load(aggregate.clone());
    let records = ash::read(query, trusted()).unwrap().into_records();
    let value = records[0].aggregates.get_name(atom!("value")).cloned().unwrap();
    let expected = expected.into();
    assert!(ash::comparable::equal(&value, &expected), "{value:?}, not {expected:?}");
    // Nothing can be sorted by lists.
    if aggregate.kind != AggregateKind::List {
        let sort = (aggregate.clone(), ash::sort::SortOrder::Asc);
        assert_error(ash::read(projects(prefix).sort(sort), trusted()), reason);
    }
    let value = Expr::reference(Ref::new(RefField::Aggregate(Arc::new(aggregate)), vec![]));
    let filtered = projects(prefix).filter(Expr::op("is_nil", value, false));
    let error = assert_error(ash::read(filtered, trusted()), reason);
    assert_eq!(error.class(), ErrorClass::Framework, "{error}");
}

/// They are computed in memory when they are loaded, and refused in filters and sorts.
#[test]
fn aggregates_without_a_translation() {
    if !start() {
        return;
    }
    project("memory", &[("ada", 1), ("ada", 1), ("bob", 2)]);
    let of = |field: &str| AggregateOpts::new().field(field);
    let days = |days: i64| Value::from(Duration::of(days, "day").unwrap());

    let max = aggregate(AggregateKind::Max, "tasks", of("time"));
    only_in_memory("memory", max, days(2), "`max` of a interval");
    let tags = aggregate(AggregateKind::List, "tasks", of("tags"));
    let lists = Value::from(vec![list!["a"]; 3]);
    only_in_memory("memory", tags, lists, "`list` of a text[]");
    let names = aggregate(AggregateKind::List, "tasks", of("name").sort("name").uniq(true));
    only_in_memory("memory", names, list!["ada 1", "bob 2"], "`list` with `uniq?`");
    let by_hand = aggregate(AggregateKind::Count, "by_hand", AggregateOpts::new());
    only_in_memory("memory", by_hand, 3, "it is manual");
    let modified = aggregate(AggregateKind::Count, "modified", AggregateOpts::new());
    only_in_memory("memory", modified, 1, "`modify_query`");
    let notes = aggregate(AggregateKind::Count, "notes", AggregateOpts::new());
    only_in_memory("memory", notes, 0, "is not in the same database");
    let custom = AggregateOpts { implementation: Some(Arc::new(Joined)), ..of("name") };
    let custom = aggregate(AggregateKind::Custom("string".into()), "tasks", custom);
    only_in_memory("memory", custom, "ada 1+ada 1+bob 2", "of a text");
    assert_eq!(loaded(projects("memory"), "names", trusted()), ["ada 1+ada 1+bob 2".into()]);
}

/// A limit is part of the relationship, so it can be translated.
#[test]
fn aggregates_over_the_first_records_only() {
    if !start() {
        return;
    }
    project("first", &[("ada", 1), ("ada", 2), ("bob", 30)]);
    let sum = aggregate(AggregateKind::Sum, "first_tasks", AggregateOpts::new().field("size"));
    let value = Expr::reference(Ref::new(RefField::Aggregate(Arc::new(sum)), vec![]));
    let query = projects("first").filter(Expr::op("==", value, 3));
    assert_eq!(names(query, trusted()).unwrap(), ["first"]);
}
