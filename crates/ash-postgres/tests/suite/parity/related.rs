//! Filters, sorts and calculations about related records, on ETS and on PostgreSQL.
//!
//! The nodes are related to each other in every way that there is. Some refer to a record that does not
//! exist. What is left out, because the results can not be the same:
//!
//! * In values, and in the `parent(..)` of `path.exists(..)`, ETS takes the first of many related
//!   records, which PostgreSQL refuses.
//! * The value of a path into something that is not a map, which ETS does not know at all.

use super::generate::Kind;
use super::queries::Comparison;
use super::*;
use crate::needs_database;
use crate::support::create_table;
use ash::expr::{Exists, Ref};
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;
use std::sync::Arc;

macro_rules! node {
    ($node:ident, $link:ident, $data_layer:ident, [$($section:tt)*], [$($link_section:tt)*], [$($more:tt)*]) => {
        resource! {
            pub $node, domain: Shop, data_layer: $data_layer;
            $($section)*
            $($more)*
            attributes {
                uuid_primary_key :id, writable?: true
                attribute :org, :string, public?: true
                attribute :text, :string, public?: true, source: :"the text"
                attribute :ci, :ci_string, public?: true
                attribute :int, :integer, public?: true
                attribute :flag, :boolean, public?: true
                attribute :mark, :atom, public?: true, constraints: [one_of: [true, false, :other]]
                attribute :meta, :map, public?: true
                attribute :hidden, :boolean, public?: true
                attribute :code, :integer, public?: true
                attribute :twin_code, :integer, public?: true
                attribute :touched, :integer, public?: true
            }
            relationships {
                belongs_to :up, $node, public?: true, attribute_public?: true
                belongs_to :marked_up, $node {
                    public? true  source_attribute :up_id  define_attribute? false
                    filter expr(not mark)
                }
                has_one :twin, $node, public?: true, source_attribute: :twin_code, destination_attribute: :code
                has_many :down, $node, public?: true, destination_attribute: :up_id
                has_many :low, $node {
                    public? true  destination_attribute :up_id
                    filter expr(int < parent(int) or is_nil(up.flag))
                }
                has_many :same, $node, public?: true, source_attribute: :text, destination_attribute: :text
                has_many :second, $node, through: [:down, :down], public?: true
                has_many :cousins, $node, through: [:up, :linked, :down], public?: true {
                    filter expr(is_nil(parent(up.int)) or int != parent(int))
                }
                has_many :links, $link, public?: true, destination_attribute: :from_id
                many_to_many :linked, $node {
                    public? true  through $link  join_relationship :links
                    source_attribute_on_join_resource :from_id
                    destination_attribute_on_join_resource :to_id
                }
                many_to_many :strongly, $node {
                    public? true  through $link  join_relationship :links
                    source_attribute_on_join_resource :from_id
                    destination_attribute_on_join_resource :to_id
                    filter expr(int > parent(links.weight) or parent(flag))
                }
            }
            calculations {
                calculate :up_int, :integer, expr(up.int) { public? true }
                calculate :above, :boolean, expr(int > up.int) { public? true }
                calculate :name, :string, expr(text || "none") { public? true }
                calculate :has_down, :boolean, expr(exists(down, flag and int >= parent(int))) { public? true }
                calculate :top, :string, expr(up.up.name) { public? true }
            }
            actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
        }
        resource! {
            pub $link, domain: Shop, data_layer: $data_layer;
            $($link_section)*
            $($more)*
            attributes {
                uuid_primary_key :id, writable?: true
                attribute :org, :string, public?: true
                attribute :from_id, :uuid, public?: true
                attribute :to_id, :uuid, public?: true
                attribute :weight, :integer, public?: true
                attribute :hidden, :boolean, public?: true
            }
            identities { identity :unique_link, [:from_id, :to_id] }
            actions { default_accept :*  defaults [:read, create: :*] }
        }
    };
}
node!(EtsNode, EtsLink, Ets, [ets { private? true  transaction_group :related }],
    [ets { private? true  transaction_group :related }], []);
node!(PostgresNode, PostgresLink, Postgres, [postgres { table "related nodes" }],
    [postgres { table "related links" }], []);
node!(EtsTenantNode, EtsTenantLink, Ets, [ets { private? true  transaction_group :related }],
[ets { private? true  transaction_group :related }], [
    resource { base_filter expr(is_nil(hidden) or not hidden) }
    multitenancy { strategy :attribute  attribute :org }
]);
node!(PostgresTenantNode, PostgresTenantLink, Postgres, [postgres { table "related_tenant_nodes" }],
[postgres { table "related_tenant_links" }], [
    resource { base_filter expr(is_nil(hidden) or not hidden) }
    multitenancy { strategy :attribute  attribute :org }
]);

const NODES: usize = 30;
const TENANTS: [&str; 2] = ["one", "two"];
/// The paths to one record at most.
const TO_ONE: &[&[&str]] = &[
    &["up"],
    &["up"],
    &["twin"],
    &["marked_up"],
    &["up", "up"],
    &["up", "twin"],
    &["twin", "marked_up"],
];
const TO_MANY: &[&[&str]] = &[
    &["down"],
    &["down"],
    &["low"],
    &["same"],
    &["second"],
    &["cousins"],
    &["linked"],
    &["strongly"],
    &["up", "down"],
    &["down", "twin"],
    &["linked", "up"],
    &["up", "linked"],
];

/// Where an expression is.
#[derive(Clone)]
struct Scopes {
    /// Whether it can be about many related records there, and in every `parent(..)` around it, the
    /// innermost last.
    many: Vec<bool>,
    /// Whether conditions have to be booleans, like in values, which have one type in PostgreSQL.
    booleans: bool,
}
impl Scopes {
    fn of_filter() -> Self {
        Scopes { many: vec![true], booleans: false }
    }
    fn of_value() -> Self {
        Scopes { many: vec![false], booleans: false }
    }
}

impl Generator {
    fn node_id(index: usize) -> String {
        format!("6b2f5a0e-93c3-4a6f-8a52-0000000001{index:02}")
    }
    fn node(&mut self, index: usize) -> Map {
        // There are no nodes with the last ids.
        let mut input = map! { id: Self::node_id(index), code: index };
        let flags: [Value; 5] =
            [true.into(), false.into(), "true".into(), "false".into(), Value::Nil];
        let marks = [true.into(), false.into(), Value::atom("other"), Value::Nil];
        input.put("org", self.pick(&TENANTS));
        input.put("text", self.pick(&[Value::Nil, "a".into(), "B".into(), "b".into()]));
        input.put("ci", self.pick(&[Value::Nil, "a".into(), "B".into(), "c".into()]));
        input.put("int", self.pick(&[Value::Nil, 1.into(), 2.into(), 3.into(), 4.into()]));
        input.put(
            "flag",
            self.pick(&marks[..2].iter().chain(&marks[3..]).cloned().collect::<Vec<_>>()),
        );
        input.put("mark", self.pick(&marks));
        input.put("hidden", self.pick(&[false.into(), false.into(), true.into(), Value::Nil]));
        input.put("twin_code", self.below(NODES * 3 / 2));
        if self.chance(75) {
            input.put("up_id", Self::node_id(self.below(NODES + 5)));
        }
        if self.chance(85) {
            input.put(
                "meta",
                map! {
                    ("flag"): self.pick(&flags),
                    ("count"): self.pick(&[Value::Nil, 1.into(), 2.into(), 2.0.into()]),
                },
            );
        }
        input
    }
    fn link(&mut self) -> Map {
        map! {
            org: self.pick(&TENANTS),
            from_id: Self::node_id(self.below(NODES)),
            to_id: Self::node_id(self.below(NODES + 5)),
            weight: self.pick(&[Value::Nil, 1.into(), 2.into(), 3.into()]),
            hidden: self.pick(&[false.into(), true.into(), Value::Nil, Value::Nil]),
        }
    }

    /// A condition with related records in every place where there can be a field.
    fn related_condition(&mut self, depth: usize, scopes: &Scopes) -> Expr {
        if depth == 0 {
            return self.related_predicate(0, scopes);
        }
        let next = depth - 1;
        match self.below(14) {
            0..=2 => self.related_condition(next, scopes).and(self.related_condition(next, scopes)),
            3..=4 => self.related_condition(next, scopes).or(self.related_condition(next, scopes)),
            5..=7 => self.related_condition(next, scopes).not(),
            8 => {
                let mut one = || self.related_condition(next, scopes);
                Expr::call("if", vec![one(), one(), one()])
            }
            9..=11 => self.exists(next, scopes),
            _ => self.related_predicate(depth, scopes),
        }
    }
    fn names(path: &[&str]) -> Vec<Atom> {
        path.iter().map(|name| Atom::new(name)).collect()
    }
    fn related_path(&mut self, many: bool) -> Vec<Atom> {
        match self.below(10) {
            0..=2 => vec![],
            3..=5 if many => Self::names(self.pick(TO_MANY)),
            _ => Self::names(self.pick(TO_ONE)),
        }
    }
    fn exists(&mut self, depth: usize, scopes: &Scopes) -> Expr {
        let many = scopes.many[scopes.many.len() - 1];
        let at_path = if self.chance(30) { self.related_path(many) } else { vec![] };
        let any_node = self.chance(8);
        let path = if self.chance(70) { self.pick(TO_MANY) } else { self.pick(TO_ONE) };
        let mut inside = scopes.clone();
        if !at_path.is_empty() {
            // `parent(..)` is about one of the records there, and so is everything outside of it.
            inside.many.fill(false);
        }
        inside.many.push(true);
        let expr =
            if self.chance(10) { true.into() } else { self.related_condition(depth, &inside) };
        let exists =
            Exists { path: Self::names(path), expr, at_path, resource: None, input: false };
        match any_node {
            // This gets the resource that is read later.
            true => Expr::call(ANY_NODE, vec![Expr::Exists(Arc::new(exists))]),
            false => Expr::Exists(Arc::new(exists)),
        }
    }
    fn related_field(&mut self, names: &[&str], scopes: &Scopes) -> Expr {
        let mut outer = 0;
        while outer + 1 < scopes.many.len() && self.chance(35) {
            outer += 1;
        }
        let path = self.related_path(scopes.many[scopes.many.len() - 1 - outer]);
        let mut field = Expr::reference(Ref::new(Atom::new(self.pick(names)).into(), path));
        if names == ["meta"] {
            let key = self.pick(&["flag", "count"]);
            field = Expr::call("get_path", vec![field, list![key].into()]);
        }
        (0..outer).fold(field, |field, _| Expr::parent(field))
    }
    fn related_value(&mut self, kind: Kind, depth: usize, scopes: &Scopes) -> Expr {
        let names: &[&str] = match kind {
            Kind::Int => &["int", "int", "code", "up_int"],
            Kind::Bool => &["flag", "flag", "above", "has_down"],
            _ => &["text", "text", "name", "top"],
        };
        match self.below(10) {
            0 if depth > 0 => {
                let condition = self.related_condition(depth - 1, scopes);
                let mut one = || self.related_value(kind, depth - 1, scopes);
                Expr::call("if", vec![condition, one(), one()])
            }
            1 if depth > 0 => {
                let operator = self.pick(&["||", "&&"]);
                let mut one = || self.related_value(kind, depth - 1, scopes);
                Expr::op(operator, one(), one())
            }
            2..=3 if depth > 0 && kind == Kind::Bool => {
                let scopes = Scopes { booleans: true, ..scopes.clone() };
                self.related_condition(depth - 1, &scopes)
            }
            _ => self.related_field(names, scopes),
        }
    }
    fn related_predicate(&mut self, depth: usize, scopes: &Scopes) -> Expr {
        let mark: [Value; 4] = [true.into(), false.into(), Value::atom("other"), "false".into()];
        let equality = self.pick(&["==", "!="]);
        match self.below(16) {
            0..=4 => {
                let kind = self.pick(&[Kind::Int, Kind::Int, Kind::Text, Kind::Bool]);
                let operators: &[&str] = match kind {
                    Kind::Int => &["==", "!=", "<", ">="],
                    _ => &["==", "!="],
                };
                let left = self.related_value(kind, depth, scopes);
                let right = match (self.chance(60), kind) {
                    (true, Kind::Int) => self.pick(&[1, 2, 3]).into(),
                    (true, Kind::Bool) => self.chance(50).into(),
                    (true, _) => self.pick(&["a", "b", "none"]).into(),
                    _ => self.related_value(kind, depth, scopes),
                };
                Expr::op(self.pick(operators), left, right)
            }
            5..=6 => {
                let kind = self.pick(&[Kind::Int, Kind::Text, Kind::Bool]);
                Expr::op("is_nil", self.related_value(kind, depth, scopes), self.chance(70))
            }
            7..=8 => self.related_value(Kind::Bool, depth, scopes),
            9..=10 => {
                let name = self.pick(&["mark", "meta"]);
                let field = self.related_field(&[name], scopes);
                match scopes.booleans {
                    true => Expr::call("if", vec![field, true.into(), false.into()]),
                    false => field,
                }
            }
            11 => {
                let left = self.related_field(&["mark"], scopes);
                // Texts are cast to atoms when they are compared with a field.
                Expr::op(equality, left, self.pick(&mark[..3]))
            }
            12 => {
                let values = [&mark[..], &[1.into(), 2.into()]].concat();
                Expr::op(equality, self.related_field(&["meta"], scopes), self.pick(&values))
            }
            13 => {
                let (name, value) =
                    self.pick(&[("mark", Value::atom("other")), ("meta", true.into())]);
                let operator = self.pick(&["||", "&&"]);
                let left = Expr::op(operator, self.related_field(&[name], scopes), value.clone());
                Expr::op(equality, left, value)
            }
            14 => {
                let (left, right) = (
                    self.related_value(Kind::Int, 0, scopes),
                    self.related_value(Kind::Int, 0, scopes),
                );
                Expr::call(
                    self.pick(&["is_distinct_from", "is_not_distinct_from"]),
                    vec![left, right],
                )
            }
            _ => {
                let items = vec![self.related_value(Kind::Int, 0, scopes), 2.into()];
                Expr::op("in", self.related_value(Kind::Int, 0, scopes), Expr::List(items))
            }
        }
    }
}
const ANY_NODE: &str = "exists in any node";

/// The expression for one of the data layers.
fn for_node(expr: &Expr, node: Resource) -> Expr {
    expr.map(&mut |expr| match expr {
        Expr::Call(call) if call.name == ANY_NODE => match &call.args[..] {
            [Expr::Exists(exists)] => Some(Expr::Exists(Arc::new(Exists {
                path: vec![],
                resource: Some(node.into()),
                expr: for_node(&exists.expr, node),
                ..(**exists).clone()
            }))),
            _ => None,
        },
        _ => None,
    })
}

fn opts_for(tenant: Option<&str>) -> Opts {
    match tenant {
        Some(tenant) => opts! { tenant: tenant },
        None => Opts::new(),
    }
}
fn check(
    pair: Pair,
    links: Pair,
    tenants: &[Option<&str>],
    generator: &mut Generator,
    count: usize,
) {
    let create = |pair: Pair, input: Map| {
        let tenant = tenants[0].and_then(|_| input.get_atom("org")).and_then(Value::as_str);
        let opts = opts_for(tenant.map(str::to_owned).as_deref());
        pair.on_both(|resource| ash::create_input(resource, input.clone(), opts.clone()).unwrap());
    };
    for index in 0..NODES {
        create(pair, generator.node(index));
    }
    // Without duplicates, which ETS needs to know which of them leads to a record.
    let mut known = vec![];
    while known.len() < NODES {
        let link = generator.link();
        let ends = (link.get_atom("from_id").cloned(), link.get_atom("to_id").cloned());
        if !known.contains(&ends) {
            known.push(ends);
            create(links, link);
        }
    }

    let mut comparison = Comparison::without_refusals();
    let same = |a: &Vec<Record>, b: &Vec<Record>| same_records(a, b);
    for index in 0..count {
        let depth = generator.below(4);
        let filter = generator.related_condition(depth, &Scopes::of_filter());
        let opts = opts_for(generator.pick(tenants));
        let query = |resource: Resource| Query::new(resource).filter(for_node(&filter, resource));
        let results = pair.on_both(|resource| {
            Ok(ash::read(query(resource).sort("id"), opts.clone())?.into_records())
        });
        let found = results.0.as_ref().map_or(0, Vec::len);
        comparison.selective += usize::from(found > 0 && found < NODES / 2);
        comparison.check(&(&filter, &opts.tenant), results, same, |a, b| difference(a, b));

        match index % 4 {
            0 => {
                let results = pair.on_both(|resource| ash::count(query(resource), opts.clone()));
                comparison.check(
                    &("count", &filter),
                    results,
                    |a, b| a == b,
                    |a, b| format!("{a} {b}"),
                );
            }
            1 => {
                let touched = pair.on_both(|resource| {
                    let opts = opts.clone().return_records(true).return_errors(true);
                    let input = map! { touched: index };
                    let result = ash::bulk_update(query(resource), "update", input, opts);
                    if let Some(error) = result.errors.unwrap_or_default().first() {
                        return Err(error.clone());
                    }
                    let mut records = result.records.unwrap_or_default();
                    records.sort_by_key(|record| record.value("id"));
                    Ok(records)
                });
                comparison.check(&("update", &filter), touched, same, |a, b| difference(a, b));
            }
            2 => {
                let kind = generator.pick(&[Kind::Int, Kind::Text, Kind::Bool]);
                let sorted = generator.related_value(kind, 2, &Scopes::of_value());
                let order = generator.sort()[0].1;
                let results = pair.on_both(|resource| {
                    let query = Query::new(resource).sort((for_node(&sorted, resource), order));
                    Ok(ash::read(query.sort("id"), opts.clone())?.into_records())
                });
                comparison.check(&("sort", &sorted, order), results, same, |a, b| {
                    let ids = |records: &[Record]| -> Vec<Value> {
                        records.iter().map(|record| record.value("code")).collect()
                    };
                    format!("{:?}\n{:?}\n{}", ids(a), ids(b), difference(a, b))
                });
            }
            _ => {
                let results = pair.on_both(|resource| {
                    let mut options = AggregateOpts::new().field("int");
                    options.filter = Some(for_node(&filter, resource));
                    let sum = vec![(atom!("sum"), AggregateKind::Sum, options)];
                    ash::aggregate(Query::new(resource), sum, opts.clone())
                });
                comparison.check(
                    &("sum", &filter),
                    results,
                    |a, b| a == b,
                    |a, b| format!("{a:?} {b:?}"),
                );
            }
        }
    }
    assert!(comparison.selective * 5 > count, "{} of {count}", comparison.selective);
}

#[test]
fn generated_filters_on_related_records() {
    needs_database!();
    let mut generator = Generator::new(seed());
    create_table(PostgresNode);
    create_table(PostgresLink);
    let (nodes, links) = (Pair::new(EtsNode, PostgresNode), Pair::new(EtsLink, PostgresLink));
    check(nodes, links, &[None], &mut generator, 200);
}
#[test]
fn generated_filters_on_related_records_of_a_tenant() {
    needs_database!();
    let mut generator = Generator::new(seed());
    create_table(PostgresTenantNode);
    create_table(PostgresTenantLink);
    let nodes = Pair::new(EtsTenantNode, PostgresTenantNode);
    let links = Pair::new(EtsTenantLink, PostgresTenantLink);
    check(nodes, links, &TENANTS.map(Some), &mut generator, 120);
}
