//! Running the parts of a filter that belong to another data layer.

use super::boolean::{in_or_eq, negate, optimized};
use super::refs::relationship_paths;
use super::{Filter, HydrateContext, expand_through_path};
use crate::actions::read::unpaginated_read;
use crate::data_layer::{Feature, can};
use crate::expr::{Exists, Ref, RefField};
use crate::resource::{ActionType, Relationship, RelationshipType};
use crate::{Atom, Domain, Expr, Opts, Query, Record, Resource, Result, Value};
use std::sync::Arc;

/// Replaces the parts of a filter that the data layer can not join with the results of reading them
/// (`Ash.Filter.run_other_data_layer_filters/4`).
pub fn run_other_data_layer_filters(
    domain: Option<Domain>,
    filter: &Filter,
    tenant: Option<&Value>,
) -> Result<Filter> {
    let runner = Runner { domain, tenant, resource: filter.resource };
    let expression = filter.expression.as_ref().map(|expr| runner.run(expr)).transpose()?;
    Ok(Filter { resource: filter.resource, expression })
}

struct Runner<'a> {
    domain: Option<Domain>,
    tenant: Option<&'a Value>,
    resource: Resource,
}
impl Runner<'_> {
    fn run(&self, expr: &Expr) -> Result<Expr> {
        match expr {
            Expr::Bool(op, ..) => {
                let operands = expr.operands(*op).into_iter().map(|operand| self.run(operand));
                let operands = operands.collect::<Result<Vec<_>>>()?.into_iter();
                Ok(operands
                    .reduce(|left, right| optimized(*op, left, right))
                    .unwrap_or_else(|| expr.clone()))
            }
            Expr::Not(inner) => Ok(negate(self.run(inner)?)),
            Expr::Exists(exists) => self.run_exists(exists),
            Expr::Op(_) | Expr::Function(_) => self.run_predicate(expr),
            expr => Ok(expr.clone()),
        }
    }
    fn run_exists(&self, exists: &Arc<Exists>) -> Result<Expr> {
        let path = [&exists.at_path[..], &exists.path[..]].concat();
        let path = expand_through_path(Some(self.resource), &path);
        match self.first_foreign_path(&path) {
            Some(foreign) if exists.related() => {
                let rest = &path[foreign.len()..];
                let expr = match rest.is_empty() {
                    true => exists.expr.clone(),
                    false => Expr::Exists(Arc::new(Exists {
                        path: rest.to_vec(),
                        at_path: vec![],
                        ..(**exists).clone()
                    })),
                };
                self.read(foreign, expr)
            }
            _ => Ok(Expr::Exists(exists.clone())),
        }
    }
    /// Runs an operator or function when everything it refers to is behind the same relationship.
    fn run_predicate(&self, expr: &Expr) -> Result<Expr> {
        let expand = |path: &[Atom]| expand_through_path(Some(self.resource), path);
        let paths: Vec<Vec<Atom>> =
            relationship_paths(expr, false).iter().map(|path| expand(path)).collect();
        let Some(foreign) = paths
            .iter()
            .filter_map(|path| self.first_foreign_path(path))
            .find(|foreign| paths.iter().all(|path| path.starts_with(foreign)))
        else {
            return Ok(expr.clone());
        };
        let relative = expr.map(&mut |e| match e {
            Expr::Ref(reference) => {
                let path = expand(&reference.relationship_path).split_off(foreign.len());
                Some(Expr::reference(Ref { relationship_path: path, ..(**reference).clone() }))
            }
            Expr::Exists(exists) if exists.related() => {
                let at_path = expand(&exists.at_path).split_off(foreign.len());
                Some(Expr::Exists(Arc::new(Exists { at_path, ..(**exists).clone() })))
            }
            _ => None,
        });
        self.read(foreign, relative)
    }

    /// The start of the path up to the first relationship that the data layer can not join.
    fn first_foreign_path<'p>(&self, path: &'p [Atom]) -> Option<&'p [Atom]> {
        let mut current = self.resource;
        for (index, name) in path.iter().enumerate() {
            let relationship = current.relationship(*name)?;
            let joined = match relationship.type_ {
                RelationshipType::ManyToMany => relationship.through(),
                _ => relationship.destination(),
            };
            if !can(current, Feature::Join(joined)) {
                return Some(&path[..=index]);
            }
            current = relationship.destination();
        }
        None
    }

    /// Reads the records at the end of the path that match, and filters by them instead.
    fn read(&self, path: &[Atom], expr: Expr) -> Result<Expr> {
        let (_, parent_path) = path.split_last().expect("the path has a relationship");
        let relationship =
            self.resource.relationship_at(path).expect("the path was followed before");
        let destination = relationship.destination();
        let action = match relationship.read_action {
            Some(action) => action,
            None => destination.require_primary_action(ActionType::Read)?.name,
        };
        let filter = Filter { resource: destination, expression: Some(expr) };
        let mut query = Query::new(destination).filter(filter);
        if let Some(filter) = &relationship.filter {
            let context =
                HydrateContext::new(destination).with_parent_stack(vec![relationship.source()]);
            let filter = Filter::parse_with(destination, filter.clone(), &context)?;
            query = query.filter(filter);
        }
        query = query.set_context(relationship.context.clone());
        query.domain = self.domain;
        query.private.internal = true;
        if let Some(tenant) = self.tenant {
            query = query.set_tenant(tenant);
        }
        let query = query.for_read(action, relationship.read_action_arguments.clone(), ());
        let opts = Opts { authorize: Some(false), ..Default::default() };
        let records = unpaginated_read(query, None, opts)?;
        // What is left may be about a join resource that can not be joined either.
        match records_to_expr(&records, relationship, parent_path) {
            expr @ Expr::Op(_) if relationship.type_ == RelationshipType::ManyToMany => {
                self.run(&expr)
            }
            expr => Ok(expr),
        }
    }
}

/// Matches the records that are related to any of `records`.
fn records_to_expr(records: &[Record], relationship: &Relationship, path: &[Atom]) -> Expr {
    if records.is_empty() {
        return false.into();
    }
    if relationship.no_attributes {
        return true.into();
    }
    let mut path = path.to_vec();
    let (resource, attribute) = match relationship.type_ {
        RelationshipType::ManyToMany => {
            path.extend(relationship.join_relationship);
            (relationship.through(), Some(relationship.destination_attribute_on_join_resource()))
        }
        _ => (relationship.source(), relationship.source_attribute),
    };
    let field = match attribute.map(|name| (name, resource.attribute(name))) {
        Some((_, Some(attribute))) => RefField::Attribute(attribute.clone()),
        Some((name, None)) => RefField::Name(name),
        None => return false.into(),
    };
    let reference = Expr::reference(Ref { resource: Some(resource), ..Ref::new(field, path) });
    let key = relationship.destination_attribute();
    let mut values: Vec<Value> = records
        .iter()
        .filter_map(|record| record.get(key))
        .filter(|value| !value.is_nil())
        .cloned()
        .collect();
    values.sort();
    values.dedup();
    if values.is_empty() { false.into() } else { in_or_eq(&reference, values) }
}
