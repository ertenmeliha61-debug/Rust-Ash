//! Satisfiability of expressions (`Ash.Expr.SAT`).
//!
//! To reason about filters, they are converted to boolean formulas over their predicates, along
//! with what is known about how the predicates on the same field relate: `x == 1` and `x == 2` are
//! never both true, and `x == 1` implies `x < 5`.

use super::template::can_return_nil;
use super::{BoolOp, Exists, Expr, Operator, Ref, RefField};
use crate::filter::predicate::{Claim, are_compared_loosely, have_equal_values, is_less, simplify};
use crate::filter::{in_or_eq, relationship_paths};
use crate::process::with_stack;
use crate::resource::RelationshipType;
use crate::{Atom, Resource, Value};
use ash_sat::Expression;
use indexmap::IndexMap;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Converts to a boolean formula over predicates, including what is known about how predicates
/// on the same field relate to each other. A predicate that is `nil` counts as false.
pub fn to_sat_expression(resource: Resource, expr: &Expr) -> Expression<Expr> {
    let formula = when(&prepare(expr, resource), true, Nil::IsFalse);
    let topics = Topics::collect([&formula]);
    let formula = topics.known_facts().into_iter().chain([topics.expand(&formula)]).collect();
    combine(formula, Expression::and).map(&mut |index| topics.predicates[*index].clone())
}
/// Whether every record that matches `candidate` also matches `filter`. `Some(false)` when no record
/// matches both, and `None` when it depends on the record.
pub(crate) fn includes(resource: Resource, filter: &Expr, candidate: &Expr) -> Option<bool> {
    // Both have to be prepared together, so that they talk about the same things.
    let both = Expr::Bool(BoolOp::And, Arc::new(filter.clone()), Arc::new(candidate.clone()));
    let Expr::Bool(_, filter, candidate) = prepare(&both, resource) else {
        unreachable!("the conjunction stays one")
    };
    let filter = when(&filter, true, Nil::IsUnknown);
    let candidate = when(&candidate, true, Nil::IsUnknown);
    let topics = Topics::collect([&filter, &candidate]);
    let (filter, candidate) = (topics.expand(&filter), topics.expand(&candidate));
    let mut known = topics.known_facts();
    known.push(candidate);
    let is_possible = |filter: Expression<usize>| {
        let formula = combine(known.iter().cloned().chain([filter]).collect(), Expression::and);
        ash_sat::Formula::from_expression(&formula).is_satisfiable()
    };
    if !is_possible(filter.clone()) {
        Some(false)
    } else if is_possible(filter.not()) {
        None
    } else {
        Some(true)
    }
}
fn prepare(expr: &Expr, resource: Resource) -> Expr {
    let expr = expr.map(&mut |e| match e {
        Expr::Ref(reference) => Some(normalize_ref(reference)),
        _ => None,
    });
    use_join_keys(&consolidate_relationships(&expr, resource), resource)
}
/// Combines many formulas into a tree that is not deeper than necessary.
fn combine<V>(
    mut formulas: Vec<Expression<V>>,
    op: fn(Expression<V>, Expression<V>) -> Expression<V>,
) -> Expression<V> {
    while formulas.len() > 1 {
        let mut pairs = std::mem::take(&mut formulas).into_iter();
        while let Some(left) = pairs.next() {
            formulas.push(match pairs.next() {
                Some(right) => op(left, right),
                None => left,
            });
        }
    }
    formulas.pop().unwrap_or(Expression::Const(true))
}

/// Where a ref was written makes no difference to its value.
fn normalize_ref(reference: &Ref) -> Expr {
    Expr::reference(Ref { input: false, bare: None, simple_equality: None, ..reference.clone() })
}

// Relationships

/// Replaces relationship paths that always lead to the same records with one of them.
fn consolidate_relationships(expr: &Expr, resource: Resource) -> Expr {
    let mut replacements: Vec<(Vec<Atom>, Vec<Atom>)> = vec![];
    let mut kept: Vec<Vec<Atom>> = vec![];
    for path in relationship_paths(expr, true) {
        let synonym =
            kept.iter().find(|kept| resource.synonymous_relationship_paths(kept, &path)).cloned();
        match synonym {
            Some(synonym) => replacements.push((path, synonym)),
            None => kept.push(path),
        }
    }
    let replace = |path: &[Atom]| {
        let replacement = replacements.iter().find(|(from, _)| from == path);
        replacement.map_or_else(|| path.to_vec(), |(_, to)| to.clone())
    };
    let mut exists_paths: Vec<(Vec<Atom>, Vec<Atom>)> = vec![];
    expr.map(&mut |e| match e {
        Expr::Ref(reference) => Some(Expr::reference(Ref {
            relationship_path: replace(&reference.relationship_path),
            ..(**reference).clone()
        })),
        Expr::Exists(exists) if exists.related() => {
            let at_path = replace(&exists.at_path);
            let related = resource.related(&at_path)?;
            let synonym = exists_paths.iter().find(|(at, path)| {
                *at == at_path && related.synonymous_relationship_paths(path, &exists.path)
            });
            let path = match synonym {
                Some((_, path)) => path.clone(),
                None => {
                    exists_paths.push((at_path.clone(), exists.path.clone()));
                    exists.path.clone()
                }
            };
            let destination = related.related(&path)?;
            let expr = with_stack(|| consolidate_relationships(&exists.expr, destination));
            Some(Expr::Exists(Arc::new(Exists { at_path, path, expr, ..(**exists).clone() })))
        }
        _ => None,
    })
}
/// Replaces refs to the attribute that a relationship joins on, such as `author.id`, with the
/// attribute on the other side of the join: `author_id`.
fn use_join_keys(expr: &Expr, resource: Resource) -> Expr {
    expr.map(&mut |e| match e {
        Expr::Ref(reference) => join_key(reference, resource).map(Expr::reference),
        Expr::Exists(exists) => {
            let related = match &exists.resource {
                Some(resource) => resource.get(),
                None => resource.related(&exists.at_path)?.related(&exists.path)?,
            };
            let expr = with_stack(|| use_join_keys(&exists.expr, related));
            Some(Expr::Exists(Arc::new(Exists { expr, ..(**exists).clone() })))
        }
        Expr::Parent(_) => Some(e.clone()),
        _ => None,
    })
}
fn join_key(reference: &Ref, resource: Resource) -> Option<Ref> {
    let (name, path) = reference.relationship_path.split_last()?;
    let source = resource.related(path)?;
    let relationship = source.relationship(*name)?;
    let joins_directly = relationship.type_ != RelationshipType::ManyToMany
        && !relationship.no_attributes
        && relationship.manual.is_none()
        && relationship.through_path.is_none();
    if !joins_directly || relationship.destination_attribute != Some(reference.name()) {
        return None;
    }
    let attribute = source.attribute(relationship.source_attribute())?;
    Some(Ref {
        field: RefField::Attribute(attribute.clone()),
        relationship_path: path.to_vec(),
        resource: Some(source),
        ..reference.clone()
    })
}

// Predicates

#[derive(Clone, Debug, PartialEq)]
enum Leaf {
    Claim {
        about: Expr,
        claim: Claim,
    },
    /// Something that nothing is known about has this value, `true` or `false`.
    Other(Expr, bool),
}
/// How to treat predicates that are `nil`, such as `x == 1` when `x` is.
#[derive(Clone, Copy, PartialEq)]
enum Nil {
    IsFalse,
    /// Neither the predicate nor its negation match.
    IsUnknown,
}
/// The formula for when an expression has a value.
fn when(expr: &Expr, value: bool, nil: Nil) -> Expression<Leaf> {
    with_stack(|| formula_of(expr, value, nil))
}
fn formula_of(expr: &Expr, value: bool, nil: Nil) -> Expression<Leaf> {
    match expr {
        Expr::Value(Value::Nil) => Expression::Const(nil == Nil::IsFalse && !value),
        Expr::Value(literal) => Expression::Const(literal.is_truthy() == value),
        Expr::Bool(op, ..) => {
            let operands = expr.operands(*op).into_iter().map(|e| when(e, value, nil)).collect();
            let all = (*op == BoolOp::And) == value;
            combine(operands, if all { Expression::and } else { Expression::or })
        }
        Expr::Not(inner) => when(inner, !value, nil),
        Expr::Custom(custom) => when(&custom.expression, value, nil),
        Expr::Op(op) => {
            if let Some(simplified) = simplify(op) {
                return when(&simplified, value, nil);
            }
            if nil == Nil::IsUnknown && op.right.is_nil() {
                return Expression::FALSE;
            }
            let is_claimed =
                |claim| Expression::Variable(Leaf::Claim { about: op.left.clone(), claim });
            match Claim::of(op) {
                Some(Claim::IsNil(is_nil)) => sign(is_claimed(Claim::IsNil(true)), is_nil == value),
                Some(claim) if value || nil == Nil::IsFalse => sign(is_claimed(claim), value),
                Some(claim) if !can_be_nil(&op.left) => is_claimed(claim).not(),
                Some(claim) => is_claimed(claim).not().and(is_claimed(Claim::IsNil(true)).not()),
                None => other(expr, value, nil),
            }
        }
        expr => other(expr, value, nil),
    }
}
fn other(expr: &Expr, value: bool, nil: Nil) -> Expression<Leaf> {
    if nil == Nil::IsFalse || !can_be_nil(expr) {
        return sign(Expression::Variable(Leaf::Other(expr.clone(), true)), value);
    }
    Expression::Variable(Leaf::Other(expr.clone(), value))
}
fn sign<V>(formula: Expression<V>, sign: bool) -> Expression<V> {
    if sign { formula } else { formula.not() }
}
/// Whether an expression can be `nil`, also because a related record does not exist.
fn can_be_nil(expr: &Expr) -> bool {
    let is_related = |e: &Expr| matches!(e, Expr::Ref(r) if !r.relationship_path.is_empty());
    can_return_nil(expr) || (!matches!(expr, Expr::Exists(_)) && expr.any(&mut |e| is_related(e)))
}

/// Everything that is claimed about one expression, with the indexes of the predicates that the
/// claims are expressed with.
struct Topic {
    about: Expr,
    limits: Vec<(Value, usize)>,
    nil_check: Option<usize>,
    one_of: Parts,
    /// The bits of the index of the part that applies, see [`Topic::at_most_one`].
    bits: Vec<usize>,
}
/// The values that are mentioned, split into disjoint sets, so that every claim is about whole sets.
struct Parts {
    parts: Vec<BTreeSet<Value>>,
    /// The index of the predicate for the first part. The others follow.
    first_predicate: usize,
    index: BTreeMap<Value, usize>,
    /// Whether different values can be equal.
    loose: bool,
}
struct Topics {
    topics: Vec<Topic>,
    predicates: Vec<Expr>,
    others: Vec<((Expr, bool), usize)>,
}
impl Topics {
    fn collect<'a>(formulas: impl IntoIterator<Item = &'a Expression<Leaf>>) -> Topics {
        let mut claims: Vec<(&Expr, Vec<&Claim>)> = vec![];
        let mut predicates: Vec<Expr> = vec![];
        let mut others: Vec<((Expr, bool), usize)> = vec![];
        let mut collect = |leaf: &'a Leaf| match leaf {
            Leaf::Claim { about, claim } => {
                match claims.iter_mut().find(|(other, _)| *other == about) {
                    Some((_, claims)) => claims.push(claim),
                    None => claims.push((about, vec![claim])),
                }
            }
            Leaf::Other(expr, value) => {
                if others.iter().all(|((other, sign), _)| (other, sign) != (expr, value)) {
                    others.push(((expr.clone(), *value), predicates.len()));
                    predicates.push(if *value { expr.clone() } else { expr.clone().not() });
                }
            }
        };
        formulas.into_iter().for_each(|formula| formula.for_each_variable(&mut collect));
        let topics = claims.into_iter().map(|(about, claims)| {
            let predicate = |op: Operator, value: Value| Expr::operator(op, about.clone(), value);
            let mut limits: BTreeSet<Value> = BTreeSet::new();
            let mut one_of = vec![];
            let mut nil_check = None;
            for claim in claims {
                match claim {
                    Claim::LessThan(limit) => {
                        limits.insert(limit.clone());
                    }
                    Claim::OneOf(values) => one_of.push(values),
                    Claim::IsNil(_) if nil_check.is_none() => {
                        nil_check = Some(predicates.len());
                        predicates.push(predicate(Operator::IsNil, true.into()));
                    }
                    Claim::IsNil(_) => {}
                }
            }
            let one_of = Parts::new(&one_of, &limits, predicates.len());
            let values = |part: &BTreeSet<Value>| part.iter().cloned().collect::<Vec<_>>();
            predicates.extend(one_of.parts.iter().map(|part| in_or_eq(about, values(part))));
            let first_limit = predicates.len();
            predicates
                .extend(limits.iter().map(|limit| predicate(Operator::LessThan, limit.clone())));
            let first_bit = predicates.len();
            let bits = match one_of.parts.len() {
                count if count <= MAX_PAIRWISE || one_of.loose => 0,
                count => usize::BITS - (count - 1).leading_zeros(),
            };
            predicates.extend((0..bits).map(|bit| {
                predicate(Operator::Eq, Value::from(format!("the value with bit {bit} set")))
            }));
            Topic {
                about: about.clone(),
                limits: limits.into_iter().zip(first_limit..).collect(),
                nil_check,
                one_of,
                bits: (first_bit..predicates.len()).collect(),
            }
        });
        let topics = topics.collect();
        Topics { topics, predicates, others }
    }
    fn expand(&self, formula: &Expression<Leaf>) -> Expression<usize> {
        formula.expand(&mut |leaf| self.expand_leaf(leaf))
    }
    fn expand_leaf(&self, leaf: &Leaf) -> Expression<usize> {
        let (about, claim) = match leaf {
            Leaf::Other(expr, value) => {
                let known =
                    (self.others.iter()).find(|((other, sign), _)| (other, sign) == (expr, value));
                return Expression::Variable(known.expect("every predicate is known").1);
            }
            Leaf::Claim { about, claim } => (about, claim),
        };
        let topic =
            self.topics.iter().find(|t| t.about == *about).expect("every claim has a topic");
        let known = "every claim is known";
        match claim {
            Claim::OneOf(values) => topic.one_of.any(values),
            Claim::LessThan(limit) => {
                let at = topic.limits.binary_search_by(|(other, _)| other.cmp(limit));
                Expression::Variable(topic.limits[at.expect(known)].1)
            }
            Claim::IsNil(_) => Expression::Variable(topic.nil_check.expect(known)),
        }
    }
    fn known_facts(&self) -> Vec<Expression<usize>> {
        let mut facts = vec![];
        self.topics.iter().for_each(|topic| topic.known_facts(&mut facts));
        // Nothing is true and false at the same time.
        for ((expr, value), index) in &self.others {
            let opposite = |((other, sign), _): &&((Expr, bool), usize)| *sign && other == expr;
            if let (false, Some((_, other))) = (value, self.others.iter().find(opposite)) {
                facts.push(Expression::Variable(*index).nand(Expression::Variable(*other)));
            }
            // The operands are not `nil` when that would make the result `nil`.
            let operands = match expr {
                Expr::Op(op) if !op.op.evaluate_nil_inputs() => vec![&op.left, &op.right],
                Expr::Function(call) if !call.func.evaluate_nil_inputs() => {
                    call.args.iter().collect()
                }
                _ => continue,
            };
            let nil_checks = self.topics.iter().filter(|topic| operands.contains(&&topic.about));
            for is_nil in nil_checks.filter_map(|topic| topic.nil_check) {
                facts.push(Expression::Variable(*index).nand(Expression::Variable(is_nil)));
            }
        }
        facts
    }
}
/// Up to this many claims are compared in pairs.
const MAX_PAIRWISE: usize = 8;

impl Topic {
    /// Adds that the expression has at most one value.
    fn at_most_one(&self, facts: &mut Vec<Expression<usize>>) {
        let values: Vec<usize> = self.one_of.predicates().collect();
        if self.bits.is_empty() {
            let parts = &self.one_of.parts;
            for (index, value) in values.iter().enumerate() {
                for (other_index, other) in values.iter().enumerate().skip(index + 1) {
                    if self.one_of.loose && have_equal_values(&parts[index], &parts[other_index]) {
                        continue;
                    }
                    facts.push(Expression::Variable(*value).nand(Expression::Variable(*other)));
                }
            }
        }
        // Comparing each pair takes too long for many claims. Instead, each claim determines the
        // bits of its index, which can only have one value.
        for (bit, is_set) in self.bits.iter().enumerate() {
            for (index, value) in values.iter().enumerate() {
                let is_set = Expression::Variable(*is_set);
                let expected = if index >> bit & 1 == 1 { is_set } else { is_set.not() };
                facts.push(Expression::Variable(*value).implies(expected));
            }
        }
    }
    fn known_facts(&self, facts: &mut Vec<Expression<usize>>) {
        self.at_most_one(facts);
        for (limit, below) in &self.limits {
            let below = Expression::Variable(*below);
            for (part, value) in self.one_of.parts.iter().zip(self.one_of.predicates()) {
                let value = Expression::Variable(value);
                match part.first().and_then(|first| is_less(first, limit)) {
                    Some(true) => facts.push(value.implies(below.clone())),
                    Some(false) => facts.push(value.nand(below.clone())),
                    None => {}
                }
            }
            for (higher, below_higher) in &self.limits {
                if is_less(limit, higher) == Some(true) {
                    facts.push(below.clone().implies(Expression::Variable(*below_higher)));
                }
            }
        }
        if let Some(is_nil) = self.nil_check {
            let limits = self.limits.iter().map(|(_, below)| *below);
            for claim in self.one_of.predicates().chain(limits) {
                facts.push(Expression::Variable(claim).nand(Expression::Variable(is_nil)));
            }
        }
    }
}
impl Parts {
    /// Splits sets into disjoint parts, so that each set is a union of parts, and all values of a
    /// part are on the same side of every limit.
    fn new(sets: &[&BTreeSet<Value>], limits: &BTreeSet<Value>, first_predicate: usize) -> Parts {
        let mut members: BTreeMap<&Value, Vec<usize>> = BTreeMap::new();
        for (index, set) in sets.iter().enumerate() {
            for value in *set {
                members.entry(value).or_default().push(index);
            }
        }
        let mut parts: IndexMap<(Vec<usize>, Vec<Option<bool>>), BTreeSet<Value>> = IndexMap::new();
        let mut index = BTreeMap::new();
        for (value, sets) in members {
            let sides = limits.iter().map(|limit| is_less(value, limit)).collect();
            let entry = parts.entry((sets, sides));
            index.insert(value.clone(), entry.index());
            entry.or_default().insert(value.clone());
        }
        let loose = are_compared_loosely(index.keys());
        Parts { parts: parts.into_values().collect(), first_predicate, index, loose }
    }
    fn predicates(&self) -> std::ops::Range<usize> {
        self.first_predicate..self.first_predicate + self.parts.len()
    }
    /// Whether any of the parts of a set applies.
    fn any(&self, values: &BTreeSet<Value>) -> Expression<usize> {
        let parts: BTreeSet<usize> = values.iter().map(|value| self.index[value]).collect();
        if parts.is_empty() {
            return Expression::Const(false);
        }
        let predicate = |part: usize| Expression::Variable(self.first_predicate + part);
        combine(parts.into_iter().map(predicate).collect(), Expression::or)
    }
}
