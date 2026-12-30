//! Loading of the data that an expression refers to.

use crate::expr::{EvalOpts, RefField, Template};
use crate::load::{LoadItem, LoadStatement};
use crate::query::{Aggregate, QueryCalculation};
use crate::{AsOf, Atom, Domain, Expr, Opts, Query, Record, Resource, Result, Value, atom};
use std::sync::Arc;

/// Who data is loaded for. Nothing is authorized.
#[derive(Clone, Copy)]
pub(super) struct LoadContext<'a> {
    pub domain: Option<Domain>,
    pub tenant: Option<&'a Value>,
    pub actor: Option<&'a Value>,
    pub as_of: Option<&'a AsOf>,
}
impl<'a> LoadContext<'a> {
    pub(super) fn of(opts: &'a EvalOpts) -> Self {
        LoadContext {
            domain: opts.domain,
            tenant: opts.tenant.as_ref(),
            actor: opts.actor.as_ref(),
            as_of: opts.as_of.as_ref(),
        }
    }
}

/// The name under which a calculation is loaded for the evaluation of an expression. It is specific
/// to the arguments, so that several refs to a calculation do not get in the way of each other.
pub fn runtime_calculation_name(calculation: &QueryCalculation) -> Value {
    Value::tuple([
        Value::Atom(atom!("Ash.Filter.Runtime")),
        calculation.name.clone(),
        Value::Atom(calculation.module.name()),
        Value::keyword(calculation.module.opts()),
        Value::map(calculation.context.arguments.clone()),
    ])
}

/// Something at the end of a relationship path.
#[derive(Clone, PartialEq)]
enum Leaf {
    /// Only the relationship.
    None,
    Field(Atom),
    Calculation(Arc<QueryCalculation>, Value),
    Aggregate(Arc<Aggregate>),
}
#[derive(Clone, PartialEq)]
pub(super) struct Needed {
    path: Vec<Atom>,
    leaf: Leaf,
}
/// What an expression refers to: on the record, and on each of the parents outside of it.
#[derive(Default)]
pub(super) struct NeededData(Vec<Vec<Needed>>);
impl NeededData {
    /// Level 0 is the record, and level 1 its closest parent.
    pub(super) fn at(&self, level: usize) -> &[Needed] {
        self.0.get(level).map_or(&[], |needed| needed)
    }
    fn add(&mut self, level: usize, needed: Needed) {
        if self.0.len() <= level {
            self.0.resize_with(level + 1, Vec::new);
        }
        if !self.0[level].contains(&needed) {
            self.0[level].push(needed);
        }
    }
}

/// Where a part of an expression is evaluated.
struct Position<'a> {
    level: usize,
    path: Vec<Atom>,
    /// Inside of an `exists` on an unrelated resource, which loads its own data.
    unrelated: bool,
    parent: Option<&'a Position<'a>>,
}
impl Position<'_> {
    fn at(&self, path: &[Atom]) -> Vec<Atom> {
        self.path.iter().chain(path).copied().collect()
    }
}

pub(super) fn needed_data(expr: &Expr) -> NeededData {
    let mut needed = NeededData::default();
    let position = Position { level: 0, path: vec![], unrelated: false, parent: None };
    visit(expr, &position, &mut needed);
    needed
}
fn visit(expr: &Expr, position: &Position<'_>, needed: &mut NeededData) {
    match expr {
        Expr::Ref(reference) => {
            if position.unrelated || reference.combinations {
                return;
            }
            let leaf = match &reference.field {
                RefField::Calculation(calculation) => {
                    Leaf::Calculation(calculation.clone(), runtime_calculation_name(calculation))
                }
                RefField::Aggregate(aggregate) => Leaf::Aggregate(aggregate.clone()),
                field => Leaf::Field(field.name()),
            };
            let path = position.at(&reference.relationship_path);
            needed.add(position.level, Needed { path, leaf });
        }
        Expr::Exists(exists) => {
            let at = Position {
                level: position.level,
                path: position.at(&exists.at_path),
                unrelated: position.unrelated,
                parent: position.parent,
            };
            let inner = Position {
                level: position.level,
                path: at.at(&exists.path),
                unrelated: position.unrelated || !exists.related(),
                parent: Some(&at),
            };
            if !position.unrelated {
                let path = if exists.related() { inner.path.clone() } else { at.path.clone() };
                needed.add(position.level, Needed { path, leaf: Leaf::None });
            }
            visit(&exists.expr, &inner, needed);
        }
        Expr::Parent(inner) => match position.parent {
            Some(parent) => visit(inner, parent, needed),
            None => {
                let level = position.level + 1;
                let parent = Position { level, path: vec![], unrelated: false, parent: None };
                visit(inner, &parent, needed)
            }
        },
        Expr::Custom(custom) => {
            visit(custom.simple_expression.as_ref().unwrap_or(&custom.expression), position, needed)
        }
        Expr::Template(Template::Ref { .. }) => {}
        other => other.children().into_iter().for_each(|child| visit(child, position, needed)),
    }
}

/// Whether a record has everything that is needed.
fn is_loaded(record: &Record, needed: &Needed) -> bool {
    let is_present = |value: Option<&Value>| {
        !matches!(value, Some(Value::NotLoaded(_) | Value::ForbiddenField(_)))
    };
    let mut current = vec![record];
    for name in &needed.path {
        let mut next = vec![];
        for record in current {
            let value = record.get(*name);
            if !is_present(value) {
                return false;
            }
            next.extend(value.into_iter().flat_map(super::scenarios::records_in));
        }
        current = next;
    }
    current.into_iter().all(|record| match &needed.leaf {
        Leaf::None => true,
        Leaf::Field(name) => is_present(record.get(*name)),
        Leaf::Calculation(_, name) => record.calculations.contains_key(name),
        Leaf::Aggregate(aggregate) => match aggregate.load {
            Some(field) => is_present(record.get(field)),
            None => record.aggregates.contains_key(&aggregate.name),
        },
    })
}
fn load_statement(needed: &Needed) -> LoadStatement {
    let (path, leaf): (&[Atom], LoadStatement) = match &needed.leaf {
        Leaf::None => match needed.path.split_last() {
            Some((last, path)) => (path, LoadItem::field(*last).into()),
            None => (&[], LoadStatement::new()),
        },
        Leaf::Field(name) => (&needed.path, LoadItem::field(*name).into()),
        Leaf::Calculation(calculation, name) => {
            let mut calculation = (**calculation).clone();
            calculation.name = name.clone();
            calculation.load = None;
            (&needed.path, LoadItem::from(calculation).into())
        }
        Leaf::Aggregate(aggregate) => (&needed.path, LoadItem::from((**aggregate).clone()).into()),
    };
    LoadStatement::at_path(path, leaf)
}

/// Loads what is missing on any of the records. `None` when nothing is.
pub(super) fn load_missing(
    records: &[&Record],
    resource: Resource,
    needed: &[Needed],
    context: LoadContext<'_>,
) -> Result<Option<Vec<Record>>> {
    let mut query = None;
    for needed in needed {
        if records.iter().any(|record| !is_loaded(record, needed)) {
            let previous = query.unwrap_or_else(|| Query::new(resource));
            query = Some(previous.load(load_statement(needed)));
        }
    }
    let Some(mut query) = query else { return Ok(None) };
    query.private.internal = true;
    let mut opts = Opts::new().authorize(false);
    opts.domain = context.domain;
    opts.tenant = context.tenant.cloned();
    opts.actor = context.actor.cloned();
    opts.as_of = context.as_of.cloned();
    let records: Vec<Record> = records.iter().map(|record| (*record).clone()).collect();
    crate::load_query(records, query, opts).map(Some)
}
/// Loads what is missing on the parents. `None` when nothing is.
pub(super) fn load_parents(
    parents: &[Record],
    needed: &NeededData,
    context: LoadContext<'_>,
) -> Result<Option<Vec<Record>>> {
    let mut loaded: Option<Vec<Record>> = None;
    for (index, parent) in parents.iter().enumerate() {
        let result = load_missing(&[parent], parent.resource, needed.at(index + 1), context)?;
        if let Some(record) = result.and_then(|mut records| records.pop()) {
            loaded.get_or_insert_with(|| parents.to_vec())[index] = record;
        }
    }
    Ok(loaded)
}

/// Loads everything that several expressions with resolved names refer to, so that they can be
/// evaluated against the records without loading anything else. Calculations are loaded under their
/// [`runtime_calculation_name`]. The options say in which domain, and for whom.
pub fn load_for_expressions(
    records: Vec<Record>,
    expressions: &[&Expr],
    resource: Resource,
    opts: &EvalOpts,
) -> Result<Vec<Record>> {
    let mut all = NeededData::default();
    for expr in expressions {
        for needed in needed_data(expr).at(0) {
            all.add(0, needed.clone());
        }
    }
    let loaded = load_missing(
        &records.iter().collect::<Vec<_>>(),
        resource,
        all.at(0),
        LoadContext::of(opts),
    )?;
    Ok(loaded.unwrap_or(records))
}
