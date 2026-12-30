//! Running the parts of a filter that belong to another data layer.
//!
//! What a data layer can not join is read first. The result is used in place of the condition:
//! `team.name == "red"` becomes `team_id in [..]`, with the ids of the teams that are called that.
//!
//! The replacement means the same as the condition would, if everything were in one data layer:
//!
//! * A condition can be unknown (`nil`), which is not the same as false: neither the condition nor its
//!   negation match. So what is negated is a part of what is read. `not (team.secret == true)` finds the
//!   teams for which that is true, and not all but the secret ones.
//! * A record can have no related record. Then the fields of the related record are `nil`, so that
//!   `is_nil(team.name)` matches, and nothing `exists`.
//! * Conditions about a relationship to many records are about the same one of them, as in
//!   `members.age > 5 and members.name == "Ada"`.
//!
//! When such conditions are mixed with conditions that only the data layer can evaluate, below a `not`
//! for example, the related records are told apart by what is known about them: `not (team.secret ==
//! true and archived)` is true for documents of teams that are not secret, and for the ones of secret
//! teams that are not archived.
//!
//! What this can not replace, such as a comparison of a related field with one of the record, is left to
//! the data layer, which reports an error if it can not evaluate it either.

use super::boolean::{in_or_eq, optimized};
use super::refs::{has_parent_expr, relationship_paths};
use super::{Filter, HydrateContext, expand_through_path};
use crate::actions::read::relationships::apply_sort;
use crate::actions::read::unpaginated_read;
use crate::data_layer::memory::raises;
use crate::data_layer::{Feature, can};
use crate::error::{AshError, ErrorKind};
use crate::expr::function::Evaluated;
use crate::expr::template::template_references;
use crate::expr::{
    BoolOp, EvalOpts, Exists, FunctionExpr, Operator, OperatorExpr, Ref, RefField, TemplateOpts,
    fill_template,
};
use crate::process::with_stack;
use crate::resource::{ActionType, Cardinality, Relationship, RelationshipType};
use crate::{Atom, Domain, Expr, Map, Opts, Query, Record, Resource, Result, Value, atom};
use indexmap::{IndexMap, IndexSet};
use std::collections::HashMap;
use std::sync::Arc;

/// Replaces the parts of a filter that the data layer can not join with the results of reading them
/// (`Ash.Filter.run_other_data_layer_filters/4`).
pub fn run_other_data_layer_filters(
    domain: Option<Domain>,
    filter: &Filter,
    tenant: Option<&Value>,
) -> Result<Filter> {
    run_other_data_layer_filters_as(domain, filter, tenant, None)
}
/// [`run_other_data_layer_filters`] for an actor, which filters of relationships can refer to.
pub fn run_other_data_layer_filters_as(
    domain: Option<Domain>,
    filter: &Filter,
    tenant: Option<&Value>,
    actor: Option<&Value>,
) -> Result<Filter> {
    let runner = Runner { domain, tenant, actor, resource: filter.resource };
    let expression = filter.expression.as_ref().map(|expr| runner.run(expr)).transpose()?;
    Ok(Filter { resource: filter.resource, expression })
}

/// Combinations of answers are read and compared one by one, so there can not be too many.
const MAX_COMBINATIONS: usize = 100;

#[derive(Clone, Copy)]
struct Runner<'a> {
    domain: Option<Domain>,
    tenant: Option<&'a Value>,
    actor: Option<&'a Value>,
    resource: Resource,
}
/// A relationship that the data layer can not join, and the path that ends with it.
struct Foreign {
    path: Vec<Atom>,
    relationship: &'static Arc<Relationship>,
}
impl Foreign {
    /// The path to the records that have the relationship.
    fn source_path(&self) -> &[Atom] {
        &self.path[..self.path.len() - 1]
    }
}

impl<'a> Runner<'a> {
    /// Replaces what the data layer can not join in an expression that is used as a filter: it only
    /// matters whether it is true.
    fn run(&self, expr: &Expr) -> Result<Expr> {
        if expr.any(&mut |expr| matches!(expr, Expr::Exists(_))) {
            return self.run_conditions(&self.run_exists(expr, true)?);
        }
        self.run_conditions(expr)
    }

    // ---------------------------------------------------------------------------------- Paths

    fn expand(&self, path: &[Atom]) -> Vec<Atom> {
        expand_through_path(Some(self.resource), path)
    }
    /// The start of the path up to the first relationship that the data layer can not join.
    fn first_foreign_path<'p>(&self, path: &'p [Atom]) -> Option<&'p [Atom]> {
        let mut current = self.resource;
        for (index, name) in path.iter().enumerate() {
            let relationship = current.relationship(*name)?;
            let joins = |other: Resource| can(current, Feature::Join(other));
            let joins_through =
                relationship.type_ != RelationshipType::ManyToMany || joins(relationship.through());
            if !joins_through || !joins(relationship.destination()) {
                return Some(&path[..=index]);
            }
            current = relationship.destination();
        }
        None
    }
    /// The paths that an expression refers to, except for the ones of what it asks to `exist`.
    fn paths(&self, expr: &Expr) -> Vec<Vec<Atom>> {
        relationship_paths(expr, false).iter().map(|path| self.expand(path)).collect()
    }
    fn first_foreign_path_in(&self, expr: &Expr) -> Option<Vec<Atom>> {
        self.paths(expr).iter().find_map(|path| self.first_foreign_path(path).map(<[_]>::to_vec))
    }
    fn foreign(&self, path: &[Atom]) -> Result<Foreign> {
        let relationship =
            self.resource.relationship_at(path).expect("the path was followed before");
        let is_impossible = |reason: &str| {
            Err(AshError::unknown(format!(
                "Cannot filter {:?} by the relationship `{}`, whose records are in another data \
                 layer: {reason}",
                relationship.source(),
                relationship.name
            )))
        };
        if relationship.manual.is_some() {
            return is_impossible("it is manual, so nobody knows which records are related");
        }
        if relationship.filter.as_ref().is_some_and(has_parent_expr) {
            return is_impossible("its filter depends on the record, because it uses `parent/1`");
        }
        let is_limited = relationship.limit.is_some() || relationship.offset.is_some();
        if is_limited && relationship.type_ == RelationshipType::ManyToMany {
            return is_impossible("it has a limit for each record");
        }
        Ok(Foreign { path: path.to_vec(), relationship })
    }

    // --------------------------------------------------------------------------------- Exists

    /// Replaces every `exists` that the data layer can not join. The result is never `nil`, like that
    /// of `exists`. `only_true_matters` allows it to be `nil` instead of `false`.
    fn run_exists(&self, expr: &Expr, only_true_matters: bool) -> Result<Expr> {
        match expr {
            Expr::Value(_) | Expr::Ref(_) | Expr::Parent(_) | Expr::Template(_) => Ok(expr.clone()),
            Expr::Bool(..) => {
                expr.try_map_children(&mut |child| self.run_exists(child, only_true_matters))
            }
            Expr::Exists(exists) => with_stack(|| self.run_one_exists(exists, only_true_matters)),
            expr => expr.try_map_children(&mut |child| self.run_exists(child, false)),
        }
    }
    fn run_one_exists(&self, exists: &Arc<Exists>, only_true_matters: bool) -> Result<Expr> {
        let within = |resource: Resource| -> Result<Expr> {
            let expr = Runner { resource, ..*self }.run(&exists.expr)?;
            Ok(Expr::Exists(Arc::new(Exists { expr, ..(**exists).clone() })))
        };
        let unchanged = || Ok(Expr::Exists(exists.clone()));
        if let Some(resource) = &exists.resource {
            return within(resource.get());
        }
        let at_path = self.expand(&exists.at_path);
        let at = self.resource.related(&at_path);
        let full = [&at_path[..], &expand_through_path(at, &exists.path)].concat();
        let Some(foreign) = self.first_foreign_path(&full) else {
            return match self.resource.related(&full) {
                Some(related) => within(related),
                None => unchanged(),
            };
        };
        // One of a record that is in another data layer itself is a condition on that record.
        if foreign.len() <= at_path.len() || has_parent_expr(&exists.expr) {
            return unchanged();
        }
        let foreign = self.foreign(foreign)?;
        let rest = &full[foreign.path.len()..];
        let condition = match rest.is_empty() {
            true => exists.expr.clone(),
            false => Expr::Exists(Arc::new(Exists {
                path: rest.to_vec(),
                at_path: vec![],
                ..(**exists).clone()
            })),
        };
        let chosen = self.chosen(&foreign)?;
        let records = self.read(&foreign, Some(condition), chosen.as_ref())?;
        if records.is_empty() {
            return Ok(false.into());
        }
        let mut between = foreign.source_path()[at_path.len()..].to_vec();
        if foreign.relationship.no_attributes {
            // It is the same for each record that has the relationship, if there is one.
            let source = foreign.source_path().to_vec();
            return Ok(match source.is_empty() {
                true => true.into(),
                false => Expr::Exists(Arc::new(Exists {
                    at_path: vec![],
                    path: source,
                    expr: true.into(),
                    ..(**exists).clone()
                })),
            });
        }
        let is_key = |keys: &[Value], path: Vec<Atom>| is_related(&foreign, keys, path);
        let keys = keys_of(&records, foreign.relationship);
        if foreign.relationship.type_ == RelationshipType::ManyToMany {
            between.extend(foreign.relationship.join_relationship);
        }
        if keys.is_empty() {
            return Ok(false.into());
        }
        if !between.is_empty() {
            let found = Expr::Exists(Arc::new(Exists {
                at_path,
                path: between,
                expr: is_key(&keys, vec![]),
                ..(**exists).clone()
            }));
            // The join resource may be in another data layer as well.
            return self.run_exists(&found, only_true_matters);
        }
        let found = is_key(&keys, at_path.clone());
        if only_true_matters || !can_have_no_key(&foreign, &at_path) {
            return Ok(found);
        }
        // Without a key, there is no related record.
        Ok(Expr::Not(Arc::new(has_no_key(&foreign, at_path))).and(found))
    }

    // ----------------------------------------------------------------------------- Conditions

    /// Replaces conditions on fields of related records.
    fn run_conditions(&self, expr: &Expr) -> Result<Expr> {
        let Expr::Bool(op, ..) = expr else { return with_stack(|| self.run_condition(expr)) };
        let mut operands: Vec<Expr> = expr.operands(*op).into_iter().cloned().collect();
        if *op == BoolOp::And {
            operands = self.join_conditions(operands);
        }
        let operands = operands.iter().map(|operand| match operand {
            // The conditions of a group belong together.
            Expr::Bool(inner, ..) if inner == op => self.run_condition(operand),
            operand => with_stack(|| self.run_conditions(operand)),
        });
        let operands = operands.collect::<Result<Vec<_>>>()?.into_iter();
        Ok(operands
            .reduce(|left, right| optimized(*op, left, right))
            .unwrap_or_else(|| expr.clone()))
    }
    /// Puts the conditions together that have to be true for the same one of many related records.
    fn join_conditions(&self, operands: Vec<Expr>) -> Vec<Expr> {
        if operands.iter().all(is_about_record) {
            return operands;
        }
        let mut groups: Vec<(IndexSet<Vec<Atom>>, Vec<Expr>)> = vec![];
        for operand in operands {
            let paths = self.paths(&operand);
            let mut shared: IndexSet<Vec<Atom>> = paths
                .iter()
                .filter_map(|path| {
                    let foreign = self.first_foreign_path(path)?;
                    self.leads_to_many(path, foreign.len() - 1).then(|| foreign.to_vec())
                })
                .collect();
            if shared.is_empty() {
                groups.push((shared, vec![operand]));
                continue;
            }
            let mut members = vec![];
            let mut at = None;
            for index in (0..groups.len()).rev() {
                if !groups[index].0.is_disjoint(&shared) {
                    let (paths, before) = groups.remove(index);
                    shared.extend(paths);
                    members.splice(0..0, before);
                    at = Some(index);
                }
            }
            members.push(operand);
            groups.insert(at.unwrap_or(groups.len()), (shared, members));
        }
        let joined = groups.into_iter().map(|(_, members)| members.into_iter().reduce(Expr::and));
        joined.flatten().collect()
    }
    /// Whether a record can have many related ones, starting at a step of a path.
    fn leads_to_many(&self, path: &[Atom], step: usize) -> bool {
        (step..path.len()).any(|index| {
            let relationship = self.resource.relationship_at(&path[..=index]);
            relationship.is_some_and(|r| r.cardinality() == Cardinality::Many)
        })
    }

    /// Replaces a condition, or several ones that are about the same record.
    fn run_condition(&self, expr: &Expr) -> Result<Expr> {
        if is_about_record(expr) {
            return Ok(expr.clone());
        }
        let Some(path) = self.first_foreign_path_in(expr) else { return Ok(expr.clone()) };
        let foreign = self.foreign(&path)?;
        let replaced = if self.is_about(expr, &path) {
            self.matching(expr, &foreign)?
        } else {
            match self.told_apart(expr, &foreign)? {
                Some(replaced) => replaced,
                None => return Ok(expr.clone()),
            }
        };
        // What is left may be about other relationships, or about a join resource that can not be
        // joined either.
        self.run(&replaced)
    }
    /// Whether the data layer at the end of the path can evaluate a condition on its own. It may not know
    /// the resource of an unrelated `exists`, and there is no path to it.
    fn is_about(&self, expr: &Expr, path: &[Atom]) -> bool {
        let paths = self.paths(expr);
        !paths.is_empty()
            && paths.iter().all(|other| other.starts_with(path))
            && !raises(expr)
            && !has_parent_expr(expr)
            && !expr.any(&mut |e| matches!(e, Expr::Exists(exists) if !exists.related()))
    }

    /// The records that have a related record for which the condition is true.
    fn matching(&self, condition: &Expr, foreign: &Foreign) -> Result<Expr> {
        let chosen = self.chosen(foreign)?;
        let relative = self.relative(condition, foreign.path.len());
        let matching = self.read(foreign, Some(relative), chosen.as_ref())?;
        let found = is_related_to(foreign, &matching);
        if self.without_record(condition, foreign) != Some(true) {
            return Ok(found);
        }
        let all = self.read(foreign, None, chosen.as_ref())?;
        Ok(optimized(BoolOp::Or, found, has_no_related(foreign, &all)))
    }

    /// Evaluates the parts of a condition that are about the related record, and replaces them with
    /// the result, for each combination of results that there is. `None` when there is a part that
    /// can not be evaluated without the record itself.
    fn told_apart(&self, expr: &Expr, foreign: &Foreign) -> Result<Option<Expr>> {
        let mut parts: Vec<Expr> = vec![];
        let known = self.replace_parts(expr, &foreign.path, &mut |part| {
            if !parts.contains(part) {
                parts.push(part.clone());
            }
            part.clone()
        });
        if known.is_none() || foreign.relationship.destination().primary_key().is_empty() {
            return Ok(None);
        }
        let with = |answers: &[Option<bool>]| {
            let replaced = self.replace_parts(expr, &foreign.path, &mut |part| {
                let index = parts.iter().position(|other| other == part);
                index.and_then(|index| answers[index]).into()
            });
            only_when_true(replaced.expect("the parts were found before"))
        };
        let without: Vec<Option<bool>> =
            parts.iter().map(|part| self.without_record(part, foreign)).collect();
        let without = with(&without);
        let chosen = self.chosen(foreign)?;
        let all = |needed: bool| match needed {
            true => self.read(foreign, None, chosen.as_ref()),
            false => Ok(vec![]),
        };

        let steps = foreign.path.len();
        let have_many = parts
            .iter()
            .flat_map(|part| self.paths(part))
            .any(|path| self.leads_to_many(&path, steps));
        let relative: Vec<Expr> = parts.iter().map(|part| self.relative(part, steps)).collect();
        let (alternatives, all) = if have_many {
            // The parts are true for some of the records behind the related one, and false for others.
            let alternatives = self.read_each_combination(&relative, foreign, &chosen, &with)?;
            (alternatives, all(!is_never_true(&without))?)
        } else {
            let unknown = with(&vec![None; parts.len()]);
            let all = all(!is_never_true(&unknown) || !is_never_true(&without))?;
            (self.read_each_part(&relative, foreign, &chosen, &all, &with)?, all)
        };
        let Some(alternatives) = alternatives else {
            return Err(AshError::new(ErrorKind::InvalidExpression)
                .with("expression", Value::expr(expr.clone()))
                .message(
                    "it combines too many conditions on records of another data layer with others",
                ));
        };
        let related = (alternatives.into_iter())
            .filter(|(expr, _)| !is_never_true(expr))
            .map(|(expr, records)| (is_related_to(foreign, &records), expr));
        let unrelated =
            (!is_never_true(&without)).then(|| (has_no_related(foreign, &all), without));
        let replaced = related
            .chain(unrelated)
            .map(|(is_one, expr)| optimized(BoolOp::And, is_one, expr))
            .reduce(|left, right| optimized(BoolOp::Or, left, right));
        Ok(Some(replaced.unwrap_or_else(|| false.into())))
    }
    /// Finds out for each part of a condition for which records it is true and for which it is false.
    /// Returns what is left of the condition, with the records that this is the case for. `None` when
    /// there are too many combinations.
    fn read_each_part(
        &self,
        parts: &[Expr],
        foreign: &Foreign,
        chosen: &Option<IndexSet<Map>>,
        all: &[Record],
        with: &dyn Fn(&[Option<bool>]) -> Expr,
    ) -> Result<Option<Vec<Alternative>>> {
        let mut known: IndexMap<Map, (Record, Vec<Option<bool>>)> = IndexMap::new();
        let unknown = vec![None; parts.len()];
        for record in all {
            known.insert(record.primary_key(), (record.clone(), unknown.clone()));
        }
        for (index, part) in parts.iter().enumerate() {
            for answer in [true, false] {
                let condition = is_answer(part, Some(answer));
                for record in self.read(foreign, Some(condition), chosen.as_ref())? {
                    let entry = known.entry(record.primary_key());
                    let (_, answers) = entry.or_insert_with(|| (record, unknown.clone()));
                    answers[index] = Some(answer);
                }
            }
        }
        let mut of_answers: HashMap<Vec<Option<bool>>, usize> = HashMap::new();
        let mut alternatives: Vec<Alternative> = vec![];
        for (record, answers) in known.into_values() {
            let index = *of_answers.entry(answers).or_insert_with_key(|answers| {
                let expr = with(answers);
                // Different answers can come to the same.
                let same = alternatives.iter().position(|(other, _)| *other == expr);
                same.unwrap_or_else(|| {
                    alternatives.push((expr, vec![]));
                    alternatives.len() - 1
                })
            });
            if alternatives.len() > MAX_COMBINATIONS {
                return Ok(None);
            }
            alternatives[index].1.push(record);
        }
        Ok(Some(alternatives))
    }
    /// [`Runner::read_each_part`] for parts that can have several answers for a record.
    fn read_each_combination(
        &self,
        parts: &[Expr],
        foreign: &Foreign,
        chosen: &Option<IndexSet<Map>>,
        with: &dyn Fn(&[Option<bool>]) -> Expr,
    ) -> Result<Option<Vec<Alternative>>> {
        const ANSWERS: [Option<bool>; 3] = [Some(true), Some(false), None];
        let count = ANSWERS.len().checked_pow(parts.len() as u32);
        let Some(count) = count.filter(|count| *count <= MAX_COMBINATIONS) else {
            return Ok(None);
        };
        let mut alternatives: Vec<Alternative> = vec![];
        for combination in 0..count {
            let answer = |index: usize| ANSWERS[combination / ANSWERS.len().pow(index as u32) % 3];
            let answers: Vec<Option<bool>> = (0..parts.len()).map(answer).collect();
            let expr = with(&answers);
            if is_never_true(&expr) {
                continue;
            }
            let conditions =
                parts.iter().zip(answers).map(|(part, answer)| is_answer(part, answer));
            let condition = conditions.reduce(Expr::and);
            alternatives.push((expr, self.read(foreign, condition, chosen.as_ref())?));
        }
        Ok(Some(alternatives))
    }
    /// Replaces the largest parts of a condition that are only about records behind the path. `None`
    /// when something else refers to them.
    fn replace_parts(
        &self,
        expr: &Expr,
        path: &[Atom],
        replace: &mut dyn FnMut(&Expr) -> Expr,
    ) -> Option<Expr> {
        let is_foreign = |other: &Vec<Atom>| self.first_foreign_path(other) == Some(path);
        if !self.paths(expr).iter().any(is_foreign) {
            return Some(expr.clone());
        }
        if self.is_about(expr, path) {
            return Some(replace(expr));
        }
        with_stack(|| match expr {
            Expr::Op(op) => {
                let left = self.replace_operand(&op.left, path, replace)?;
                let right = self.replace_operand(&op.right, path, replace)?;
                Some(Expr::Op(Arc::new(OperatorExpr { op: op.op, left, right })))
            }
            Expr::Function(call) => {
                let is_if = call.func.name() == atom!("if");
                let args = call.args.iter().map(|arg| match is_if {
                    // Its result is used as a condition, so that is what its arguments are.
                    true => self.replace_parts(arg, path, replace),
                    false => self.replace_operand(arg, path, replace),
                });
                let args = args.collect::<Option<Vec<_>>>()?;
                Some(match &args[..] {
                    [Expr::Value(condition), when_true, rest @ ..] if is_if => {
                        match condition.is_truthy() {
                            true => when_true.clone(),
                            false => rest.first().cloned().unwrap_or(Expr::Value(Value::Nil)),
                        }
                    }
                    _ => Expr::Function(Arc::new(FunctionExpr { args, ..(**call).clone() })),
                })
            }
            Expr::Not(inner) => Some(match self.replace_parts(inner, path, replace)? {
                Expr::Value(Value::Bool(value)) => (!value).into(),
                Expr::Value(Value::Nil) => Expr::Value(Value::Nil),
                inner => inner.not(),
            }),
            Expr::Bool(op, left, right) => {
                let left = self.replace_parts(left, path, replace)?;
                Some(both(*op, left, self.replace_parts(right, path, replace)?))
            }
            _ => None,
        })
    }
    /// [`Runner::replace_parts`] for something whose value matters. Only conditions have one of the
    /// three answers.
    fn replace_operand(
        &self,
        operand: &Expr,
        path: &[Atom],
        replace: &mut dyn FnMut(&Expr) -> Expr,
    ) -> Option<Expr> {
        let is_condition = match operand {
            Expr::Op(op) => op.op.is_predicate(),
            Expr::Function(call) => call.func.predicate(),
            operand => matches!(operand, Expr::Bool(..) | Expr::Not(_) | Expr::Exists(_)),
        };
        if is_condition {
            return self.replace_parts(operand, path, replace);
        }
        let paths = self.paths(operand);
        let is_foreign = |other: &Vec<Atom>| self.first_foreign_path(other) == Some(path);
        (!paths.iter().any(is_foreign)).then(|| operand.clone())
    }

    /// A condition as seen from further along the path.
    fn relative(&self, condition: &Expr, steps: usize) -> Expr {
        condition.map(&mut |e| match e {
            Expr::Ref(reference) => {
                let path = self.expand(&reference.relationship_path).split_off(steps);
                Some(Expr::reference(Ref { relationship_path: path, ..(**reference).clone() }))
            }
            Expr::Exists(exists) if exists.related() => {
                let at_path = self.expand(&exists.at_path).split_off(steps);
                Some(Expr::Exists(Arc::new(Exists { at_path, ..(**exists).clone() })))
            }
            _ => None,
        })
    }
    /// The answer for a record without a related one, `None` when it is unknown.
    fn without_record(&self, condition: &Expr, foreign: &Foreign) -> Option<bool> {
        let source = foreign.relationship.source();
        let mut record = Record::new(source);
        record.fields.insert(foreign.relationship.name, Value::Nil);
        let opts = EvalOpts {
            record: Some(record),
            resource: Some(source),
            tenant: self.tenant.cloned(),
            actor: self.actor.cloned(),
            ..Default::default()
        };
        let condition = self.relative(condition, foreign.path.len() - 1);
        match crate::expr::eval_hydrated(&condition, &opts) {
            Ok(Evaluated::Known(value)) => value.clone().into_option().map(|_| value.is_truthy()),
            // Not every function of a data layer can be evaluated here. Nothing is known then.
            Ok(Evaluated::Unknown) | Err(_) => None,
        }
    }

    // -------------------------------------------------------------------------------- Reading

    /// The primary keys of the records that are related, when only some of the ones with the right
    /// key are, such as the latest one.
    fn chosen(&self, foreign: &Foreign) -> Result<Option<IndexSet<Map>>> {
        let relationship = foreign.relationship;
        let limit = relationship.limit.or(relationship.from_many.then_some(1));
        let offset = relationship.offset.unwrap_or(0);
        if limit.is_none() && offset == 0 {
            return Ok(None);
        }
        let mut positions: HashMap<Value, usize> = HashMap::new();
        let mut chosen = self.read(foreign, None, None)?;
        chosen.retain(|record| {
            let key = record.value(relationship.destination_attribute());
            let position = positions.entry(key).or_default();
            *position += 1;
            *position > offset && limit.is_none_or(|limit| *position <= offset + limit)
        });
        Ok(Some(chosen.iter().map(Record::primary_key).collect()))
    }
    /// Reads the records at the end of the path that match a condition, in the order of the
    /// relationship.
    fn read(
        &self,
        foreign: &Foreign,
        condition: Option<Expr>,
        chosen: Option<&IndexSet<Map>>,
    ) -> Result<Vec<Record>> {
        let relationship = foreign.relationship;
        let destination = relationship.destination();
        let action = match relationship.read_action {
            Some(action) => action,
            None => destination.require_primary_action(ActionType::Read)?.name,
        };
        let mut query = Query::new(destination);
        if let Some(condition) = condition {
            query = query.filter(Filter { resource: destination, expression: Some(condition) });
        }
        if let Some(filter) = &relationship.filter {
            let context =
                HydrateContext::new(destination).with_parent_stack(vec![relationship.source()]);
            let filter =
                Filter::parse_with(destination, self.fill(filter, relationship)?, &context)?;
            query = query.filter(filter);
        }
        query = apply_sort(query, relationship)?;
        query = query.set_context(relationship.context.clone());
        query.domain = self.domain;
        query.private.internal = true;
        if let Some(tenant) = self.tenant {
            query = query.set_tenant(tenant);
        }
        if !relationship.no_attributes {
            query = query.ensure_selected(&[relationship.destination_attribute().as_str()]);
        }
        let query = query.for_read(action, relationship.read_action_arguments.clone(), ());
        let opts =
            Opts { authorize: Some(false), actor: self.actor.cloned(), ..Default::default() };
        let mut records = unpaginated_read(query, None, opts)?;
        if let Some(chosen) = chosen {
            records.retain(|record| chosen.contains(&record.primary_key()));
        }
        Ok(records)
    }
    /// Fills in the actor and the like in the filter of a relationship.
    fn fill(&self, filter: &Expr, relationship: &Relationship) -> Result<Expr> {
        let is_template = &mut |expr: &Expr| matches!(expr, Expr::Template(_));
        if !template_references(filter, is_template) {
            return Ok(filter.clone());
        }
        let filled = fill_template(
            filter,
            &TemplateOpts {
                actor: self.actor,
                tenant: self.tenant,
                context: Some(&relationship.context),
                ..Default::default()
            },
        )?;
        if template_references(&filled, is_template) {
            return Err(AshError::unknown(format!(
                "Cannot filter {:?} by the relationship `{}`, whose records are in another data \
                 layer: nobody knows the values in its filter `{filled:?}` here",
                relationship.source(),
                relationship.name
            )));
        }
        Ok(filled)
    }
}

/// Whether an expression is only about the attributes of the record itself.
fn is_about_record(expr: &Expr) -> bool {
    !expr.any(&mut |expr| match expr {
        Expr::Ref(reference) => {
            !reference.relationship_path.is_empty()
                || !matches!(reference.field, RefField::Attribute(_))
        }
        Expr::Exists(_) => true,
        _ => false,
    })
}
/// What is left of a condition, and the related records that this is the case for.
type Alternative = (Expr, Vec<Record>);

/// Matches when a condition has this answer, `None` when it is unknown.
fn is_answer(condition: &Expr, answer: Option<bool>) -> Expr {
    match answer {
        Some(true) => condition.clone(),
        Some(false) => condition.clone().not(),
        None => Expr::operator(Operator::IsNil, condition.clone(), true),
    }
}
/// `left op right`, simplified where that makes no difference to any data layer.
fn both(op: BoolOp, left: Expr, right: Expr) -> Expr {
    let (decides, continues) = match op {
        BoolOp::And => (Expr::is_false as fn(&Expr) -> bool, Expr::is_true as fn(&Expr) -> bool),
        BoolOp::Or => (Expr::is_true as fn(&Expr) -> bool, Expr::is_false as fn(&Expr) -> bool),
    };
    match (left, right) {
        (left, _) if decides(&left) => left,
        (left, right) if continues(&left) => right,
        (left, right) if op == BoolOp::And && continues(&right) => left,
        (_, right) if op == BoolOp::Or && decides(&right) => right,
        (left, right) => Expr::Bool(op, Arc::new(left), Arc::new(right)),
    }
}
/// Whether an expression is `false` or `nil`, whatever the record is.
fn is_never_true(expr: &Expr) -> bool {
    match expr {
        Expr::Value(value) => !value.is_truthy(),
        Expr::Bool(BoolOp::And, left, right) => is_never_true(left) || is_never_true(right),
        Expr::Bool(BoolOp::Or, left, right) => is_never_true(left) && is_never_true(right),
        _ => false,
    }
}
/// Leaves out what does not make an expression true.
fn only_when_true(expr: Expr) -> Expr {
    match &expr {
        expr if is_never_true(expr) => false.into(),
        Expr::Bool(op, left, right) => {
            let (left, right) =
                (only_when_true((**left).clone()), only_when_true((**right).clone()));
            both(*op, left, right)
        }
        _ => expr,
    }
}

// ------------------------------------------------------------------------------ Matching by key

/// The different values that related records are found by.
fn keys_of(records: &[Record], relationship: &Relationship) -> Vec<Value> {
    if relationship.no_attributes {
        return vec![];
    }
    let key = relationship.destination_attribute();
    let mut keys: Vec<Value> = records
        .iter()
        .filter_map(|record| record.get(key))
        .filter(|value| !value.is_nil())
        .cloned()
        .collect();
    keys.sort();
    keys.dedup();
    keys
}
/// The field with the key of the related record. `path` leads to the records that have the
/// relationship, or to the join resource.
fn key_ref(foreign: &Foreign, path: Vec<Atom>) -> Expr {
    let relationship = foreign.relationship;
    let (resource, name) = match relationship.type_ {
        RelationshipType::ManyToMany => {
            (relationship.through(), relationship.destination_attribute_on_join_resource())
        }
        _ => (relationship.source(), relationship.source_attribute()),
    };
    let field = match resource.attribute(name) {
        Some(attribute) => RefField::Attribute(attribute.clone()),
        None => RefField::Name(name),
    };
    Expr::reference(Ref { resource: Some(resource), ..Ref::new(field, path) })
}
fn is_related(foreign: &Foreign, keys: &[Value], path: Vec<Atom>) -> Expr {
    if foreign.relationship.no_attributes {
        return true.into();
    }
    match keys.is_empty() {
        true => false.into(),
        false => in_or_eq(&key_ref(foreign, path), keys.to_vec()),
    }
}
/// The path from the resource to the field with the key.
fn key_path(foreign: &Foreign) -> Vec<Atom> {
    let mut path = foreign.source_path().to_vec();
    if foreign.relationship.type_ == RelationshipType::ManyToMany {
        path.extend(foreign.relationship.join_relationship);
    }
    path
}
/// Matches the records that are related to any of `records`.
fn is_related_to(foreign: &Foreign, records: &[Record]) -> Expr {
    if records.is_empty() {
        return false.into();
    }
    is_related(foreign, &keys_of(records, foreign.relationship), key_path(foreign))
}
/// Whether the field with the key can be `nil`, also because there is no record at `path`.
fn can_have_no_key(foreign: &Foreign, path: &[Atom]) -> bool {
    let relationship = foreign.relationship;
    let key = relationship.source().attribute(relationship.source_attribute());
    !path.is_empty() || key.is_none_or(|key| key.allow_nil)
}
fn has_no_key(foreign: &Foreign, path: Vec<Atom>) -> Expr {
    Expr::operator(Operator::IsNil, key_ref(foreign, path), true)
}
/// Matches the records that have no related record. `all` are the ones there are.
fn has_no_related(foreign: &Foreign, all: &[Record]) -> Expr {
    let relationship = foreign.relationship;
    if relationship.no_attributes {
        return all.is_empty().into();
    }
    let keys = keys_of(all, relationship);
    if keys.is_empty() {
        return true.into();
    }
    if relationship.type_ == RelationshipType::ManyToMany {
        // Rows of the join resource can also lead to records that do not exist.
        return Expr::Exists(Arc::new(Exists {
            path: relationship.join_relationship.into_iter().collect(),
            expr: is_related(foreign, &keys, vec![]),
            at_path: foreign.source_path().to_vec(),
            resource: None,
            input: false,
        }))
        .not();
    }
    let path = foreign.source_path().to_vec();
    let is_other = is_related(foreign, &keys, path.clone()).not();
    match can_have_no_key(foreign, &path) {
        true => has_no_key(foreign, path).or(is_other),
        false => is_other,
    }
}
