//! Input that is long or nests deeply must not need so much stack that the whole program ends, which
//! is what happens when a stack overflows. Test threads have 2 MB, like most threads of a server.

use crate::support::assert_error;
use ash::filter::FilterInput;
use ash::page::PageOpts;
use ash::prelude::*;
use ash::{ErrorKind, LoadStatement};
use serde::Deserialize;

domain! {
    pub Forest;
    authorization { authorize :when_requested }
    resources { allow_unregistered? true }
}
resource! {
    pub Node, domain: Forest, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :level, :integer, public?: true
        attribute :owner, :string, public?: true, default: "ada"
        attribute :data, :map, public?: true
        attribute :tree, Tree, public?: true
    }
    relationships {
        belongs_to :parent, Node { public? true  attribute_writable? true }
        has_many :children, Node { public? true  destination_attribute :parent_id }
    }
    calculations {
        calculate :named, :string, expr(name <> ^arg(:suffix)) {
            public? true
            argument :suffix, :string, default: "!"
        }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        read :with_data { argument :data, :map }
        action :echo, :map { argument :data, :map  run |input, _| Ok(input.get_argument("data")) }
    }
    policies {
        policy always() {
            authorize_if expr(owner == ^actor(:name) or parent.owner == ^actor(:name))
        }
    }
    field_policies {
        field_policy :name { authorize_if expr(owner == ^actor(:name)) }
        field_policy :* { authorize_if always() }
    }
}
resource! {
    pub Tree, data_layer: :embedded;
    attributes {
        attribute :name, :string, public?: true
        attribute :inner, Tree, public?: true
        attribute :more, {:array, Tree}, public?: true
    }
}
resource! {
    pub Branch, domain: Forest, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships {
        belongs_to :parent, Branch { public? true  attribute_writable? true }
        has_many :children, Branch { public? true  destination_attribute :parent_id }
    }
    actions {
        defaults [:read, create: :*, update: :*]
        create :grow {
            accept [:name]
            argument :parent, :map
            argument :children, {:array, :map}
            change manage_relationship(:parent, on_no_match: {:create, :grow})
            change manage_relationship(:children, on_no_match: {:create, :grow})
        }
        update :rename {
            require_atomic? false
            accept [:name]
            argument :children, {:array, :map}
            change manage_relationship(:children, on_match: {:update, :rename})
        }
        destroy :fell {
            primary? true
            require_atomic? false
            change cascade_destroy(:children, action: :fell, after_action?: false)
        }
    }
}

fn ada() -> Opts {
    opts! { actor: map! { name: "ada" }, authorize: true }
}
/// An object with a single key, as in JSON.
fn object(key: &str, value: impl Into<Value>) -> Value {
    Value::map(Map::from_iter([(Value::str(key), value.into())]))
}
fn nested(depth: usize, innermost: Value, around: impl Fn(Value) -> Value) -> Value {
    (0..depth).fold(innermost, |value, _| around(value))
}
/// A chain of nodes, each the parent of the next one. They are called `n0`, `n1` and so on, and the
/// last one is returned.
fn chain(length: usize) -> Record {
    let mut last: Option<Record> = None;
    for level in 0..length {
        let parent = last.map(|node| node["id"].clone());
        let input = map! { name: format!("n{level}"), level: level, parent_id: parent };
        last = Some(ash::create_input(Node, input, ()).unwrap());
    }
    last.unwrap()
}
fn levels(query: Query) -> Vec<Value> {
    let nodes = ash::read(query.sort("level"), ada()).unwrap().into_records();
    nodes.iter().map(|node| node["level"].clone()).collect()
}
/// Does everything with a filter that is usually done with one.
fn use_filter(input: Value) -> Vec<Value> {
    let query = Node::query().filter_input(input);
    assert_eq!(query.errors, []);
    assert!(!format!("{query:?}").is_empty());
    assert_eq!(query.filter, query.clone().filter);
    let found = levels(query.clone());
    let page = ash::read(query.clone().sort_input("level").limit(1), ada()).unwrap();
    assert_eq!(page.len(), found.len().min(1));
    assert_eq!(ash::count(query.clone(), ada()).unwrap(), found.len());
    let updated = ash::bulk_update(query, "update", map! { owner: "ada" }, ada());
    assert_eq!(updated.status, ash::BulkStatus::Success);
    found
}

#[test]
fn many_alternatives() {
    chain(3);
    let names = (0..10_000).map(|i| object("name", format!("n{}", i + 1)));
    assert_eq!(use_filter(object("or", Value::list(names))), [1.into(), 2.into()]);
    let levels = (0..2_000).map(|i| object("level", object("gt", i)));
    assert_eq!(use_filter(object("or", Value::list(levels))), [1.into(), 2.into()]);
    let parents = (0..1_000).map(|i| object("parent", object("name", format!("n{}", i + 1))));
    assert_eq!(use_filter(object("or", Value::list(parents))), [2.into()]);
}
#[test]
fn many_conditions() {
    chain(3);
    let conditions = |i: usize| object("level", object("not_eq", i + 1));
    let all: Vec<Value> = (0..5_000).map(conditions).collect();
    assert_eq!(use_filter(object("and", Value::list(all.clone()))), [0.into()]);
    // A list of statements means the same.
    let query = Node::query().filter_input(Value::list(all));
    assert_eq!(levels(query), [0.into()]);
    let more = (0..5_000).fold(Node::query(), |query, i| query.filter(expr!(level != ^(i + 1))));
    assert_eq!(levels(more), [0.into()]);
}
#[test]
fn long_expressions_of_the_application() {
    chain(3);
    let any = (0..20_000).map(|i| expr!(level == ^(i + 1))).reduce(Expr::or).unwrap();
    assert!(any == any.clone());
    assert_eq!(format!("{any:?}").matches(" or ").count(), 19_999);
    assert_eq!(levels(Node::query().filter(any)), [1.into(), 2.into()]);
}
#[test]
fn long_chains_keep_the_order_of_their_operands() {
    let names: Vec<String> = (0..300).map(|i| format!("n{i}")).collect();
    let expected: Vec<String> = names.iter().map(|name| format!("name == {name:?}")).collect();
    for count in [2, 16, 17, 18, 19, 33, 100, 300] {
        let statements = names[..count].iter().map(|name| object("name", name.as_str()));
        let of_input = Node::query().filter_input(object("or", Value::list(statements)));
        let exprs = names[..count].iter().map(|name| expr!(name == ^name));
        let of_expr = Node::query().filter(exprs.reduce(Expr::or).unwrap());
        for query in [of_input, of_expr] {
            let shown = format!("{:?}", query.filter.unwrap());
            let shown = shown.trim_start_matches("#Ash.Filter<").trim_end_matches('>');
            assert_eq!(shown.split(" or ").collect::<Vec<_>>(), expected[..count]);
        }
    }
}

/// How deeply JSON can be nested with the default settings of `serde_json`.
const DEEPEST_JSON: usize = 127;

#[test]
fn deeply_nested_statements() {
    chain(3);
    let name = |name: &str| object("name", name);
    let not = nested(DEEPEST_JSON - 1, name("n0"), |inner| object("not", inner));
    assert_eq!(use_filter(not), [0.into()]);
    let of_field = nested(DEEPEST_JSON - 2, object("eq", "n0"), |inner| object("not", inner));
    assert_eq!(use_filter(object("name", of_field)), [1.into(), 2.into()]);
    let alternating = nested(31, name("n0"), |inner| {
        let both = object("and", Value::list([inner, object("level", object("lt", 5))]));
        object("or", Value::list([both, name("n1")]))
    });
    assert_eq!(use_filter(alternating), [0.into(), 1.into()]);
}
#[test]
fn deeply_nested_relationships() {
    chain(52);
    let first = object("name", "n0");
    let parents = nested(50, first, |inner| object("parent", inner));
    assert_eq!(use_filter(parents), [50.into()]);
    let last = object("name", "n51");
    let children = nested(50, last, |inner| object("children", inner));
    assert_eq!(use_filter(children), [1.into()]);

    let path = format!("{}.level", ["parent"; 50].join("."));
    let sorted = Node::query().sort_input(format!("-{path},level"));
    let page = opts! { page: PageOpts { limit: Some(2), ..Default::default() } };
    let page = ash::read(sorted, page.or(ada())).unwrap().into_page().unwrap();
    let shown: Vec<Value> = page.results.iter().map(|node| node["level"].clone()).collect();
    assert_eq!(shown, [Value::from(0), 1.into()]);

    let load = (0..50).fold(LoadStatement::from(["named"]), |nested, _| {
        LoadStatement(vec![("parent", nested).into(), "named".into()])
    });
    let node = ash::read_one(Node::query().filter(expr!(level == 51)).load(load.clone()), ada());
    let mut node = node.unwrap().unwrap();
    assert_eq!(node, node.clone());
    assert!(format!("{load:?} {node:?}").contains("n1!"));
    for _ in 0..50 {
        node = node["parent"].clone().into_record().unwrap();
    }
    assert_eq!(node["named"], "n1!".into());
}

#[test]
fn deeply_nested_values() {
    let json = format!("{}1{}", "{\"a\":[".repeat(63), "]}".repeat(63));
    let data: Value = serde_json::from_str(&json).unwrap();
    let node = ash::create_input(Node, map! { data: data.clone() }, ()).unwrap();
    assert_eq!(node["data"], data);
    assert!(format!("{node:?} {}", node.to_json()).contains("\"a\""));
    assert_eq!(ash::update_input(&node, map! { data: data.clone() }, ()).unwrap(), node);
    let found = Node::query().filter(expr!(data == ^data.clone())).sort("data");
    assert_eq!(ash::read(found, ()).unwrap().len(), 1);
    let input = ash::ActionInput::for_action(Node, "echo", map! { data: data.clone() }, ());
    assert_eq!(ash::run_action(input, ()).unwrap(), data);

    let tree = nested(42, object("name", "leaf"), |inner| {
        object("more", Value::list([object("inner", inner)]))
    });
    let node = ash::create_input(Node, map! { tree: tree }, ()).unwrap();
    let stored = ash::reload(&node, ()).unwrap();
    assert_eq!(stored["tree"], node["tree"]);
    let mut leaf = stored["tree"].clone();
    for _ in 0..42 {
        leaf = leaf.field("more").as_list().unwrap()[0].field("inner");
    }
    assert_eq!(leaf.field("name"), "leaf".into());
}

/// Runs something in a thread with less stack than most have.
fn with_little_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(512 * 1024).spawn(f).unwrap().join().unwrap();
}

#[test]
fn deeply_nested_input_of_relationships_needs_no_large_stack() {
    with_little_stack(|| {
        let branches = || ash::read(Branch, ()).unwrap().into_records();
        let grow = |input: Value| {
            let input = input.as_map().unwrap().clone();
            ash::create_input(Branch, input, opts! { action: "grow" }).unwrap()
        };
        grow(nested(DEEPEST_JSON - 1, object("name", "root"), |inner| object("parent", inner)));
        assert_eq!(branches().len(), DEEPEST_JSON);

        let children = |inner| object("children", Value::list([inner]));
        let root = grow(nested(DEEPEST_JSON / 2, object("name", "leaf"), children));
        assert_eq!(branches().len(), DEEPEST_JSON + 64);

        let child_of = |id: &Value| {
            branches()
                .into_iter()
                .find(|branch| branch["parent_id"] == *id)
                .map(|b| b["id"].clone())
        };
        let ids = std::iter::successors(child_of(&root["id"]), child_of).collect::<Vec<_>>();
        assert_eq!(ids.len(), 63);
        let renamed = ids.iter().rev().fold(Value::Nil, |inner, id| {
            let children = inner.into_option().map(|inner| Value::list([inner]));
            map! { id: id.clone(), name: "renamed", children: children }.into()
        });
        let input = map! { children: Value::list([renamed]) };
        ash::update_input(&root, input, opts! { action: "rename" }).unwrap();
        let is_renamed = |branch: &Record| branch["name"] == "renamed".into();
        assert_eq!(branches().iter().filter(|branch| is_renamed(branch)).count(), 63);

        ash::destroy(&root, ()).unwrap();
        assert_eq!(branches().len(), DEEPEST_JSON);
    });
}
#[test]
fn deeply_nested_embedded_lists_need_no_large_stack() {
    with_little_stack(|| {
        let around = |inner| object("more", Value::list([inner]));
        let tree = nested(63, object("name", "leaf"), around);
        let node = ash::create_input(Node, map! { tree: tree }, ()).unwrap();
        let stored = ash::reload(&node, ()).unwrap();
        assert_eq!(stored["tree"], node["tree"]);
        assert!(format!("{stored:?}").contains("leaf"));
        let updated = ash::update_input(&stored, map! { name: "a" }, ()).unwrap();
        assert_eq!(updated["tree"], node["tree"]);
    });
}
#[test]
fn deeply_nested_queries_need_no_large_stack() {
    with_little_stack(|| {
        chain(3);
        for name in ["parent", "children"] {
            let input = nested(DEEPEST_JSON - 1, object("name", "n0"), |inner| object(name, inner));
            assert_eq!(use_filter(input), []);
        }
        let load = nested(DEEPEST_JSON, Value::atom("name"), |inner| kw! { parent: inner }.into());
        let query = Node::query().load(LoadStatement::from_value(&load).unwrap());
        assert_eq!(format!("{query:?}").matches("[parent: ").count(), DEEPEST_JSON);
        assert_eq!(ash::read(query, ()).unwrap().len(), 3);
    });
}

/// Where the stack is when something is hashed or written.
#[derive(Default)]
struct StackAddresses(Vec<usize>);
impl StackAddresses {
    fn add(&mut self) {
        let local = 0u8;
        self.0.push(std::hint::black_box(&raw const local) as usize);
    }
}
impl std::hash::Hasher for StackAddresses {
    fn write(&mut self, _: &[u8]) {
        self.add();
    }
    fn finish(&self) -> u64 {
        0
    }
}
impl std::fmt::Write for StackAddresses {
    fn write_str(&mut self, _: &str) -> std::fmt::Result {
        self.add();
        Ok(())
    }
}
#[test]
fn small_values_need_no_other_stack() {
    use std::fmt::Write;
    use std::hash::Hash;
    // How far away from this thread's stack values are hashed and written at most.
    let distance = |value: &Value| {
        let mut addresses = StackAddresses::default();
        value.hash(&mut addresses);
        write!(addresses, "{value:?}").unwrap();
        addresses.add();
        let here = addresses.0.pop().unwrap();
        addresses.0.iter().map(|address| address.abs_diff(here)).max().unwrap()
    };
    with_little_stack(move || {
        let small = object("a", Value::list([object("b", 1), Value::tuple([1])]));
        assert!(distance(&small) < 256 * 1024);
        // A large one gets one, which is also what it needs to be dropped.
        let large = || nested(3_000, 1.into(), |inner| Value::list([object("a", inner)]));
        let (left, right) = ash::process::with_stack(|| (large(), large()));
        assert!(distance(&left) > 256 * 1024);
        assert!(left == right);
        ash::process::with_stack(|| drop((left, right)));
    });
}

/// Deeper than input may be, but not so deep that a test could not drop it.
const TOO_DEEP: usize = 500;

#[test]
fn statements_that_nest_too_deeply_are_refused() {
    let around: [fn(Value) -> Value; 5] = [
        |inner| object("not", inner),
        |inner| object("or", Value::list([inner])),
        |inner| object("parent", inner),
        |inner| Value::list([inner]),
        |inner| Value::keyword(kw! { not: inner }),
    ];
    for around in around {
        let input = nested(TOO_DEEP, object("name", "n0"), around);
        let query = Node::query().filter_input(input.clone());
        assert_eq!(query.errors.len(), 1);
        assert_eq!(query.errors[0].kind(), ErrorKind::InvalidFilterValue);
        assert_error(ash::read(query, ()), "Invalid filter value: is nested too deeply");
        assert!(Filter::parse_input(Node::resource(), FilterInput::from(input)).is_err());
    }
    let predicate = nested(TOO_DEEP, object("eq", "n0"), |inner| object("not", inner));
    assert!(!Node::query().filter_input(object("name", predicate)).valid);
    let value = nested(TOO_DEEP, 1.into(), |inner| object("a", inner));
    assert!(!Node::query().filter_input(object("data", object("eq", value))).valid);
    let expr = (0..TOO_DEEP).fold(expr!(name == "n0"), |inner, _| inner.not());
    assert!(!Node::query().filter_input(expr.clone()).valid);
    // The application may write what it wants.
    assert!(Node::query().filter(expr).valid);
}
#[test]
fn values_that_nest_too_deeply_are_refused() {
    let around: [fn(Value) -> Value; 3] = [
        |inner| object("a", inner),
        |inner| map! { a: Value::list([inner]) }.into(),
        |inner| object("inner", inner),
    ];
    for around in around {
        let value = nested(TOO_DEEP, 1.into(), around);
        for name in ["data", "tree"] {
            let input = Map::from_iter([(Value::str(name), value.clone())]);
            let result = ash::create_input(Node, input.clone(), ());
            assert_error(result, "is nested too deeply");
            let node = ash::create_input(Node, (), ()).unwrap();
            assert_error(ash::update_input(&node, input, ()), "is nested too deeply");
        }
        let input = map! { data: value.clone() };
        let query = Node::query().for_read("with_data", input.clone(), ());
        assert_error(ash::read(query, ()), "is nested too deeply");
        let input = ash::ActionInput::for_action(Node, "echo", input, ());
        assert_error(ash::run_action(input, ()), "is nested too deeply");
        let filter = object("named", object("input", object("suffix", value.clone())));
        assert!(!Node::query().filter_input(filter).valid);
        assert!(LoadStatement::from_value(&value).is_err());
    }
    let load = nested(TOO_DEEP, Value::atom("name"), |inner| kw! { parent: inner }.into());
    assert_eq!(LoadStatement::from_value(&load).unwrap_err().kind(), ErrorKind::InvalidLoad);
}
#[test]
fn values_that_nest_too_deeply_are_not_deserialized() {
    // Other formats than JSON do not all have a limit of their own.
    let json = |depth: usize| {
        (0..depth).fold(serde_json::json!(1), |inner, i| match i % 2 {
            0 => serde_json::json!([inner]),
            _ => serde_json::json!({ "a": inner }),
        })
    };
    assert_eq!(Value::deserialize(json(128)).unwrap(), Value::from(json(128)));
    let error = Value::deserialize(json(129)).unwrap_err();
    assert_eq!(error.to_string(), "the value is nested too deeply");
    assert!(Value::deserialize(json(TOO_DEEP)).is_err());

    let text = r#"{"a": [1, -2, 1.5, "b", true, null, {}], "big": 18446744073709551615}"#;
    let expected: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), Value::from(expected));
}
#[test]
fn sorting_by_a_path_that_is_too_long_is_refused() {
    let path = |length: usize| format!("{}.name", vec!["parent"; length].join("."));
    assert!(Node::query().sort_input(path(128)).valid);
    let query = Node::query().sort_input(path(10_000));
    assert_eq!(query.errors[0].kind(), ErrorKind::UnsortableField);
    assert_error(ash::read(query, ()), "as the path of relationships is too long");
}
