//! References to values whose stored form can not be compared (`Ash.Type.storage_stability/1`).

use super::boolean::{Step, visit};
use super::names::member_type;
use super::refs::{CalculationCache, list_refs};
use super::{HydrateContext, hydrate_refs};
use crate::expr::{Operator, Ref, RefField};
use crate::process::with_stack;
use crate::query::QueryCalculation;
use crate::resource::Attribute;
use crate::types::{self, StorageStability, TypeRef};
use crate::{Expr, Keyword, Resource, Value};
use std::sync::Arc;

/// Whether an expression with resolved names refers to fields with unstable storage outside of nil
/// checks. A data layer can not evaluate such an expression.
pub fn references_unstable_storage(expr: &Expr) -> bool {
    !unstable_storage_refs(expr).is_empty()
}
/// The refs to fields with unstable storage, outside of nil checks. Looks into calculations and
/// unrelated `exists` too.
pub fn unstable_storage_refs(expr: &Expr) -> Vec<Ref> {
    let mut finder = Finder::new();
    finder.find(expr);
    finder.refs
}
/// Like [`unstable_storage_refs`], for an expression whose names are not resolved yet.
pub fn unstable_storage_refs_in(expr: &Expr, resource: Resource) -> Vec<Ref> {
    let mut finder = Finder::new();
    finder.resolve_and_find(expr, Some(resource));
    finder.refs
}

struct Finder {
    calculations: CalculationCache<Vec<Ref>>,
    refs: Vec<Ref>,
}
impl Finder {
    fn new() -> Self {
        Finder { calculations: CalculationCache::new(), refs: vec![] }
    }
    fn add(&mut self, reference: &Ref) {
        if !self.refs.contains(reference) {
            self.refs.push(reference.clone());
        }
    }
    fn find(&mut self, expr: &Expr) {
        with_stack(|| self.find_in(expr));
    }
    fn find_in(&mut self, expr: &Expr) {
        visit(expr, &mut |e| {
            match e {
                Expr::Op(op) if op.op == Operator::IsNil && can_check_nil(&op.left) => {
                    self.find(&op.right);
                }
                Expr::Exists(exists) => self.find(&exists.expr),
                Expr::Parent(inner) => self.find(inner),
                Expr::UpsertConflict(field) => {
                    if let RefField::Attribute(attribute) = field
                        && !is_stable(&attribute.type_, &attribute.constraints)
                    {
                        self.add(&Ref::new(field.clone(), vec![]));
                    }
                }
                Expr::Ref(reference) => match &reference.field {
                    RefField::Calculation(calculation) => {
                        self.calculation_refs(calculation, reference.resource);
                    }
                    RefField::Attribute(attribute)
                        if !is_stable(&attribute.type_, &attribute.constraints) =>
                    {
                        self.add(reference);
                    }
                    RefField::Aggregate(aggregate) => {
                        if let Some(type_) = &aggregate.type_
                            && !is_stable(type_, &aggregate.constraints)
                        {
                            self.add(reference);
                        }
                    }
                    _ => {}
                },
                _ => {
                    if let Some((reference, attribute, path)) = attribute_path(e)
                        && let Some((type_, constraints)) =
                            type_at_path(&attribute.type_, &attribute.constraints, path)
                    {
                        if !is_stable(&type_, &constraints) {
                            self.add(reference);
                        }
                    } else {
                        return Step::Continue;
                    }
                }
            }
            Step::Skip
        });
    }
    fn calculation_refs(
        &mut self,
        calculation: &Arc<QueryCalculation>,
        resource: Option<Resource>,
    ) {
        if !calculation.module.has_expression() {
            return;
        }
        let nested = match self.calculations.get(calculation, resource) {
            Some(nested) => nested,
            None => {
                // Ends the recursion for calculations that use themselves.
                self.calculations.set(calculation, resource, vec![]);
                let outer = std::mem::take(&mut self.refs);
                let expr = calculation.module.expression(&calculation.context);
                self.resolve_and_find(&expr, resource);
                let nested = std::mem::replace(&mut self.refs, outer);
                self.calculations.set(calculation, resource, nested.clone());
                nested
            }
        };
        nested.iter().for_each(|reference| self.add(reference));
    }
    /// Resolves the names in the expression first. If that fails, looks up the attributes by name,
    /// so that a failure never hides unstable storage.
    fn resolve_and_find(&mut self, expr: &Expr, resource: Option<Resource>) {
        let context = HydrateContext { resource, root_resource: resource, ..Default::default() };
        if let Ok(expr) = hydrate_refs(expr, &context) {
            return self.find(&expr);
        }
        for reference in list_refs(expr, false, false) {
            let RefField::Name(name) = reference.field else { continue };
            let related = resource.and_then(|r| r.related(&reference.relationship_path));
            if let Some(attribute) = related.and_then(|r| r.attribute(name))
                && !is_stable(&attribute.type_, &attribute.constraints)
            {
                let field = RefField::Attribute(attribute.clone());
                self.add(&Ref { field, resource: related, ..reference });
            }
        }
    }
}

fn is_stable(type_: &TypeRef, constraints: &Keyword) -> bool {
    types::storage_stability(type_, constraints) == StorageStability::Stable
}
fn can_check_nil(expr: &Expr) -> bool {
    match expr {
        Expr::Ref(reference) => !matches!(reference.field, RefField::Calculation(_)),
        expr => attribute_path(expr).is_some_and(|(_, attribute, path)| {
            type_at_path(&attribute.type_, &attribute.constraints, path).is_some()
        }),
    }
}
/// The parts of `attribute[:key][0]`.
fn attribute_path(expr: &Expr) -> Option<(&Ref, &Attribute, &[Value])> {
    let Expr::Function(call) = expr else { return None };
    match &call.args[..] {
        [Expr::Ref(reference), Expr::Value(Value::List(path))]
            if call.func.name() == "get_path" =>
        {
            match &reference.field {
                RefField::Attribute(attribute) => Some((reference, attribute, path)),
                _ => None,
            }
        }
        _ => None,
    }
}
/// The type of the value at a path, or of the first container on the way that has stable storage.
fn type_at_path(
    type_: &TypeRef,
    constraints: &Keyword,
    path: &[Value],
) -> Option<(TypeRef, Keyword)> {
    let Some((key, rest)) = path.split_first() else {
        return Some((type_.clone(), constraints.clone()));
    };
    let module = match type_ {
        TypeRef::Array(inner) => {
            key.as_int()?;
            let items = constraints.get_keyword("items").cloned().unwrap_or_default();
            return type_at_path(inner, &items, rest);
        }
        TypeRef::Module(module) => *module,
    };
    if is_stable(type_, constraints) {
        return Some((type_.clone(), constraints.clone()));
    }
    if let Some(new_type) = module.new_type() {
        let constraints = new_type.type_constraints(constraints, &new_type.subtype_constraints());
        return type_at_path(&new_type.subtype_of(), &constraints, path);
    }
    if let Some(resource) = module.embedded_resource() {
        let attribute = resource.attribute(key.as_text()?)?;
        return type_at_path(&attribute.type_, &attribute.constraints, rest);
    }
    let fields = constraints.get_keyword("fields")?;
    let (_, config) = fields.iter().find(|(name, _)| Some(name.as_str()) == key.as_text())?;
    let (type_, constraints) = member_type(config)?;
    type_at_path(&type_, &constraints, rest)
}

/// Replaces `field[:key]` with a ref to `field` that has the type of the value at that path, so
/// that a stable field of a container with unstable storage can still be used. Leaves paths alone
/// whose type is not known.
pub fn resolve_get_path_types(expr: &Expr) -> Expr {
    expr.map(&mut |e| match e {
        Expr::Exists(_) | Expr::Parent(_) => Some(e.clone()),
        e => {
            let (reference, attribute, path) = attribute_path(e)?;
            let (type_, constraints) =
                type_at_path(&attribute.type_, &attribute.constraints, path)?;
            // A container with an unstable value is not sortable, but its stable fields are.
            let sortable = attribute.sortable
                || (!is_stable(&attribute.type_, &attribute.constraints)
                    && is_stable(&type_, &constraints));
            let attribute = Attribute { type_, constraints, sortable, ..attribute.clone() };
            let field = RefField::Attribute(Arc::new(attribute));
            Some(Expr::reference(Ref { field, ..reference.clone() }))
        }
    })
}
