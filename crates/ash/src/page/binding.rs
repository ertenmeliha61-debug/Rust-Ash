//! What an encrypted keyset is of: the resource, the read action, the tenant and the sort of its query.
//!
//! The action counts because of the records that only its own filter keeps out of a page: their order
//! would tell how hidden values compare. The filters of the client do not count, since it can always
//! ask for both records in one page.
//!
//! The sort is described the way it was asked for. Reading a query resolves its sort for the actor
//! and the current time, and the pages of a client stay valid when these change. So values that the
//! sort takes from the actor or the context, with templates like `^actor(:id)`, do not count either.

use super::codec;
use super::keyset::resource_field;
use crate::expr::{Expr, Ref, RefField, Template};
use crate::process::with_stack;
use crate::query::{Aggregate, QueryCalculation};
use crate::resource::calculation::builtins::Expression;
use crate::resource::{ActionType, CalculationDef, DefaultValue, MultitenancyMode};
use crate::sort::{Sort, SortItem};
use crate::{Atom, Keyword, Map, Query, Resource, TypeRef, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// What the calculations and aggregates in the sort of a query were before the read replaced them.
#[derive(Clone, Debug, Default)]
pub struct Origins(Vec<(RefField, RefField)>);
impl Origins {
    /// Compares a query with the one that a step of the read made of it.
    pub(crate) fn remember(before: &Query, after: &mut Query) {
        let mut origins = std::mem::take(&mut after.private.read.sort_origins);
        if before.sort.len() == after.sort.len() {
            for (before, after) in before.sort.iter().zip(&after.sort) {
                origins.add(&before.field, &after.field);
            }
        }
        for (before, after) in before.combination_of.iter().zip(&after.combination_of) {
            for (name, calculation) in &after.calculations {
                if let Some(before) = before.calculations.get(name) {
                    let field = |c: &QueryCalculation| RefField::Calculation(Arc::new(c.clone()));
                    origins.add(&field(before), &field(calculation));
                }
            }
        }
        after.private.read.sort_origins = origins;
    }
    fn add(&mut self, before: &RefField, after: &RefField) {
        let can_be_found = is_same(after, after);
        if can_be_found && !is_same(before, after) {
            self.0.push((after.clone(), self.of(before).clone()));
        }
    }
    fn of<'a>(&'a self, field: &'a RefField) -> &'a RefField {
        let found = self.0.iter().find(|(replaced, _)| is_same(replaced, field));
        found.map_or(field, |(_, origin)| origin)
    }
}
/// Whether two calculations or aggregates share their implementation. A step that replaces it makes
/// a new one.
fn is_same(left: &RefField, right: &RefField) -> bool {
    match (left, right) {
        (RefField::Calculation(left), RefField::Calculation(right)) => same_module(left, right),
        (RefField::Aggregate(left), RefField::Aggregate(right)) => Arc::ptr_eq(left, right),
        _ => false,
    }
}
fn same_module(left: &QueryCalculation, right: &QueryCalculation) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(&left.module), Arc::as_ptr(&right.module))
}

/// The associated data of the keysets of a query. It is the same in every process of a program.
pub(super) struct Binding {
    pub digest: [u8; 32],
    /// Whether no other sort has the same digest. Otherwise keysets can only refer to their record,
    /// which tells nothing in another sort.
    pub is_exact: bool,
}
impl Binding {
    /// `sort` is the one of the query, in the direction of the whole result.
    pub fn new(query: &Query, sort: &Sort) -> Binding {
        let resource = query.resource;
        let read = &query.private.read;
        let mut description = Description { bytes: vec![], is_exact: true };
        description.text(&resource.name());
        // Without an action, a query is read with the primary one.
        let primary = || resource.primary_action(ActionType::Read);
        let action = query.action.as_ref().or_else(primary).map(|action| action.name);
        description.value(&action.into());
        if resource.multitenancy_strategy().is_some() {
            description.tenant(query.to_tenant.as_ref());
        }
        // Where the client chose the field, its hidden values count as `nil`.
        let hidden = match query.sort_input_indices.is_empty() {
            true => vec![],
            false => resource.protected_fields(),
        };
        description.count(sort.len());
        for (index, item) in sort.iter().enumerate() {
            let field = read.sort_origins.of(&item.field);
            let from_input = query.sort_input_indices.contains(&index);
            let is_hidden = resource_field(field).is_some_and(|name| hidden.contains(&name));
            description.flag(from_input && is_hidden);
            description.order(item);
            description.field(field);
        }
        // Their calculations can be sorted by, and replace the fields that have the same name.
        description.count(query.combination_of.len());
        for combination in &query.combination_of {
            description.count(combination.calculations.len());
            for (name, calculation) in &combination.calculations {
                let field = RefField::Calculation(Arc::new(calculation.clone()));
                description.text(name);
                description.field(read.sort_origins.of(&field));
            }
        }
        let digest = Sha256::new()
            .chain_update([description.is_exact.into()])
            .chain_update(&description.bytes)
            .finalize();
        Binding { digest: digest.into(), is_exact: description.is_exact }
    }
}

/// Everything starts with what it is, and everything of variable length with its length, so that no
/// two descriptions are the same by accident.
struct Description {
    bytes: Vec<u8>,
    is_exact: bool,
}
impl Description {
    fn text(&mut self, text: &str) {
        codec::write_bytes(text.as_bytes(), &mut self.bytes);
    }
    fn count(&mut self, count: usize) {
        codec::write_uint(count as u128, &mut self.bytes);
    }
    fn flag(&mut self, flag: bool) {
        self.bytes.push(flag.into());
    }
    fn names(&mut self, names: &[Atom]) {
        self.count(names.len());
        names.iter().for_each(|name| self.text(name));
    }
    /// For what has no form that is the same in every process.
    fn unknown(&mut self) {
        self.is_exact = false;
        self.text("unknown");
    }

    fn tenant(&mut self, tenant: Option<&Value>) {
        match tenant {
            Some(Value::Record(record)) => {
                self.text("record");
                self.text(&record.resource.name());
                self.map(&record.primary_key());
            }
            tenant => self.value(tenant.unwrap_or(&Value::Nil)),
        }
    }
    fn order(&mut self, item: &SortItem) {
        self.flag(item.order.is_ascending());
        self.flag(item.order.nils_first());
    }
    fn sort(&mut self, sort: &Sort) {
        self.count(sort.len());
        for item in sort {
            self.order(item);
            self.field(&item.field);
        }
    }

    // Fields

    fn field(&mut self, field: &RefField) {
        match field {
            RefField::Calculation(calculation) => self.calculation(calculation),
            RefField::Aggregate(aggregate) => self.aggregate(aggregate),
            field => {
                self.text("field");
                self.text(&field.name());
            }
        }
    }
    fn calculation(&mut self, calculation: &QueryCalculation) {
        let arguments = &calculation.context.arguments;
        if let Some((resource, definition)) = definition(calculation) {
            self.text("calculation");
            self.text(&resource.name());
            self.text(&definition.name);
            self.count(arguments.len());
            for (name, value) in arguments {
                self.value(name);
                let is_computed = definition.arguments.iter().any(|argument| {
                    name.as_text() == Some(argument.name.as_str())
                        && matches!(argument.default, Some(DefaultValue::Lazy(_)))
                });
                // The default may be another one for each page, like the current time, and nobody
                // knows whether this is the default.
                if is_computed { self.unknown() } else { self.value(value) }
            }
        } else {
            let module = &calculation.module;
            self.text("module");
            self.text(&module.name());
            match module.as_any().and_then(|module| module.downcast_ref::<Expression>()) {
                Some(expression) => self.expr(&expression.expr),
                None => {
                    // Implementations that say nothing about their options may differ in them.
                    let opts = module.opts();
                    if opts.is_empty() { self.unknown() } else { self.keyword(&opts) }
                }
            }
            self.type_(calculation.type_.as_ref(), &calculation.constraints);
            self.map(arguments);
        }
        self.flag(calculation.authorize);
        self.multitenancy(calculation.multitenancy);
    }
    fn aggregate(&mut self, aggregate: &Aggregate) {
        if let Some(name) = aggregate.agg_name {
            self.text("aggregate");
            self.text(&aggregate.resource.name());
            self.text(&name);
            return;
        }
        self.text("ad hoc aggregate");
        self.text(&aggregate.resource.name());
        self.flag(aggregate.related);
        self.names(&aggregate.relationship_path);
        self.text(aggregate.kind.as_str());
        if aggregate.implementation.is_some() {
            self.unknown();
        }
        self.count(aggregate.field.iter().len());
        aggregate.field.iter().for_each(|field| self.field(field));
        self.type_(aggregate.type_.as_ref(), &aggregate.constraints);
        self.value(&aggregate.default_value);
        for flag in [aggregate.uniq, aggregate.include_nil, aggregate.authorize] {
            self.flag(flag);
        }
        self.multitenancy(aggregate.multitenancy);
        self.value(&aggregate.read_action.into());
        self.map(&aggregate.read_action_arguments);
        self.count(aggregate.join_filters.len());
        for (path, filter) in &aggregate.join_filters {
            self.names(path);
            self.expr(filter);
        }
        self.count(aggregate.query.iter().len());
        aggregate.query.iter().for_each(|query| self.aggregated(query));
    }
    /// The query for the records of an aggregate.
    fn aggregated(&mut self, query: &Query) {
        self.text(&query.resource.name());
        self.value(&query.action.as_ref().map(|action| action.name).into());
        self.map(&query.arguments_map());
        let filter = query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
        self.expr(filter.unwrap_or(&Expr::Value(Value::Nil)));
        self.sort(&query.sort);
        self.count(query.distinct.iter().len());
        query.distinct.iter().for_each(|distinct| self.sort(distinct));
        self.sort(&query.distinct_sort);
        self.tenant(query.to_tenant.as_ref());
        self.value(&query.as_of.clone().map(Value::from).into());
        if query.limit.is_some() || query.offset != 0 || !query.combination_of.is_empty() {
            self.unknown();
        }
    }
    fn multitenancy(&mut self, mode: Option<MultitenancyMode>) {
        self.text(mode.map_or("", |mode| mode.as_str()));
    }
    fn type_(&mut self, type_: Option<&TypeRef>, constraints: &Keyword) {
        self.value(&type_.into());
        self.keyword(constraints);
    }

    // Expressions and values

    fn expr(&mut self, expr: &Expr) {
        with_stack(|| match expr {
            Expr::Value(value) => self.value(value),
            Expr::Ref(reference) => self.reference(reference),
            Expr::Call(call) => {
                self.text(if call.operator { "operator" } else { "call" });
                self.names(&call.relationship_path);
                self.text(&call.name);
                self.exprs(&call.args);
                let named = call.named.as_deref().unwrap_or_default();
                self.count(named.len());
                for (name, value) in named {
                    self.text(name);
                    self.expr(value);
                }
            }
            Expr::Bool(op, ..) => {
                self.text(if *op == crate::expr::BoolOp::And { "and" } else { "or" });
                let operands = expr.operands(*op);
                self.count(operands.len());
                operands.into_iter().for_each(|operand| self.expr(operand));
            }
            Expr::Not(expr) => {
                self.text("not");
                self.expr(expr);
            }
            Expr::Parent(expr) => {
                self.text("parent");
                self.expr(expr);
            }
            Expr::Op(op) => {
                self.text("resolved operator");
                self.text(&op.op.name());
                self.expr(&op.left);
                self.expr(&op.right);
            }
            Expr::Function(function) => {
                self.text("function");
                self.text(&function.func.name());
                self.text(function.func.module());
                self.exprs(&function.args);
                self.map(&function.extra);
            }
            Expr::Custom(custom) => {
                self.text("custom");
                self.text(&custom.module.name());
                self.text(custom.module.module());
                self.exprs(&custom.arguments);
            }
            Expr::Exists(exists) => {
                self.text("exists");
                self.names(&exists.at_path);
                self.names(&exists.path);
                self.value(&exists.resource.as_ref().map(|resource| resource.get()).into());
                self.flag(exists.input);
                self.expr(&exists.expr);
            }
            Expr::UpsertConflict(field) => {
                self.text("upsert_conflict");
                self.field(field);
            }
            Expr::List(items) => {
                self.text("list");
                self.exprs(items);
            }
            Expr::Tuple(items) => {
                self.text("tuple");
                self.exprs(items);
            }
            Expr::Map(items) => {
                self.text("map");
                self.count(items.len());
                for (key, value) in items {
                    self.expr(key);
                    self.expr(value);
                }
            }
            Expr::Template(template) => self.template(template),
        })
    }
    fn exprs(&mut self, exprs: &[Expr]) {
        self.count(exprs.len());
        exprs.iter().for_each(|expr| self.expr(expr));
    }
    fn reference(&mut self, reference: &Ref) {
        self.text(if reference.combinations { "combinations" } else { "ref" });
        self.names(&reference.relationship_path);
        self.flag(reference.input);
        self.field(&reference.field);
    }
    fn template(&mut self, template: &Template) {
        let (kind, name) = match template {
            Template::Actor(path) => {
                self.text("actor");
                return self.values(path);
            }
            Template::Context(path) => {
                self.text("context");
                return self.values(path);
            }
            Template::Ref { path, name } => {
                self.text("template ref");
                self.exprs(path);
                return self.expr(name);
            }
            Template::Tenant => return self.text("tenant"),
            Template::Arg(name) => ("arg", name),
            Template::AtomicRef(name) => ("atomic_ref", name),
            Template::Combinations(name) => ("combinations", name),
            Template::Previous(name) => ("previous", name),
        };
        self.text(kind);
        self.text(name);
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Expr(expr) => self.expr(expr),
            Value::List(items) => {
                self.text("list");
                self.values(items);
            }
            Value::Tuple(items) => {
                self.text("tuple");
                self.values(items);
            }
            Value::Map(map) => {
                self.text("map");
                self.map(map);
            }
            Value::Keyword(keyword) => {
                self.text("keyword");
                self.keyword(keyword);
            }
            Value::Type(type_) => {
                self.text("type");
                self.text(&type_.name());
            }
            Value::Regex(regex) => {
                self.text("regex");
                self.text(regex.0.as_str());
            }
            value => match (value.as_resource(), codec::encode(value)) {
                (Some(resource), _) => {
                    self.text("resource");
                    self.text(&resource.name());
                }
                (None, Some(bytes)) => {
                    self.text("value");
                    codec::write_bytes(&bytes, &mut self.bytes);
                }
                (None, None) => self.unknown(),
            },
        }
    }
    fn values(&mut self, values: &[Value]) {
        self.count(values.len());
        values.iter().for_each(|value| self.value(value));
    }
    fn map(&mut self, map: &Map) {
        self.count(map.len());
        for (key, value) in map {
            self.value(key);
            self.value(value);
        }
    }
    fn keyword(&mut self, keyword: &Keyword) {
        self.count(keyword.len());
        for (name, value) in keyword.iter() {
            self.text(name);
            self.value(value);
        }
    }
}

/// The definition of a calculation of a resource, unless it was given another implementation.
fn definition(calculation: &QueryCalculation) -> Option<(Resource, &'static CalculationDef)> {
    let resource = calculation.context.resource?;
    let definition = resource.calculation(calculation.calc_name?)?;
    let modules = (Arc::as_ptr(&calculation.module), Arc::as_ptr(&definition.calculation));
    std::ptr::addr_eq(modules.0, modules.1).then_some((resource, &**definition))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::calc;
    use crate::resource::calculation::calculation_each;
    use crate::resource::{Attribute, ResourceDsl};
    use crate::sort::SortOrder;
    use std::sync::LazyLock;

    static POST: LazyLock<Resource> = LazyLock::new(|| {
        ResourceDsl::new("BindingUnitPost")
            .add(Attribute::uuid_primary_key("id"))
            .add(Attribute::new("title", "string"))
            .add(Attribute::new("score", "integer"))
            .build()
            .unwrap()
    });
    fn binding(calculation: QueryCalculation) -> Binding {
        let query = Query::new(*POST).sort((calculation, SortOrder::Asc));
        assert_eq!(query.errors, []);
        Binding::new(&query, &query.sort)
    }

    #[test]
    fn expressions_that_look_alike_are_told_apart() {
        let title = || Expr::field("title");
        let score = |value: Expr| Expr::field("score").eq(value);
        let is_a = || title().eq("a");
        let expressions = || {
            vec![
                title(),
                "title".into(),
                Atom::new("title").into(),
                Expr::arg("title"),
                Expr::parent(title()),
                is_a(),
                title().eq(Atom::new("a")),
                title().eq(Expr::actor("title")),
                title().eq(Expr::context("title")),
                title().eq(Expr::Template(Template::Tenant)),
                title().is_in(["a", "bc"]),
                title().is_in(["ab", "c"]),
                title().is_in(["a, bc"]),
                score(1.into()),
                score(1.0.into()),
                score("1".into()),
                score(Value::Nil.into()),
                score(1.into()).and(is_a()),
                score(1.into()).or(is_a()),
                score(1.into()).and(is_a()).not(),
                score(1.into()).not().and(is_a()),
                Expr::call("round", vec![1.into(), 2.into()]),
                Expr::op("round", 1, 2),
            ]
        };
        let digests = |expressions: Vec<Expr>| -> Vec<[u8; 32]> {
            let bindings = expressions.into_iter().map(|expr| binding(calc(expr, None).unwrap()));
            bindings.inspect(|binding| assert!(binding.is_exact)).map(|b| b.digest).collect()
        };
        let all = digests(expressions());
        assert_eq!(all, digests(expressions()));
        for (index, digest) in all.iter().enumerate() {
            let same = all.iter().position(|other| other == digest);
            assert_eq!(same, Some(index), "{:?}", expressions()[index]);
        }
        let typed = |type_: &str| binding(calc(title(), Some(type_.into())).unwrap()).digest;
        assert_ne!(typed("string"), typed("ci_string"));
    }

    #[test]
    fn what_has_no_description_is_not_exact() {
        let opaque = calc(Expr::field("score").eq(Value::opaque(1)), None).unwrap();
        assert!(!binding(opaque).is_exact);
        let closure = calculation_each(|record, _| Ok(record.value("score")));
        let closure = QueryCalculation::new("x", closure, None, Keyword::new()).unwrap();
        assert!(!binding(closure).is_exact);
    }
}
