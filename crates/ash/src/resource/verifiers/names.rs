//! Verifies that the names in expressions, policies, validations and changes exist.
//!
//! There are two kinds of wrong names. Some fail whenever they are used, such as a field in an expression, and
//! are errors. Others make a rule that never applies: `policy action(:updat)` protects nothing, and nobody
//! ever hears about it. These are warnings, since a fragment with rules for several resources can name
//! something that only some of them have.

use super::Report;
use super::validations::{for_each_leaf, for_each_place};
use crate::error::jaro_distance;
use crate::expr::{Call, Exists, Ref, RefField, Template};
use crate::filter::parts;
use crate::policy::checks::{
    ActionName, CanRead, ChangingAttributes, ChangingRelationships, ExpressionCheck, FilteringOn,
    Loading, RelatesToActorVia, RelatingToActor, ResourceIs, Selecting,
};
use crate::policy::{CheckRef, PolicyCheck};
use crate::resource::transformers::auto_types;
use crate::resource::*;
use crate::{Atom, Domain, Expr, Resource, Value};
use reactor::Location;

// --------------------------------------------------------------------------------- Expressions

/// Looks for names in an expression that do not exist.
struct Names {
    resource: Resource,
    /// The resources around this one, which `parent(..)` refers to. The innermost one is the last.
    parents: Vec<Resource>,
    /// `None` when they are not known, or are checked by others.
    arguments: Option<Vec<Atom>>,
    /// What does not exist, for people.
    unknown: Vec<String>,
    /// Arguments that no action has. A caller or a change can still set them.
    unknown_arguments: Vec<Atom>,
}
impl Names {
    fn new(resource: Resource) -> Self {
        Names {
            resource,
            parents: vec![],
            arguments: None,
            unknown: vec![],
            unknown_arguments: vec![],
        }
    }
    fn inside_of(self, parent: Resource) -> Self {
        Names { parents: vec![parent], ..self }
    }
    fn with_arguments(self, arguments: Vec<Atom>) -> Self {
        Names { arguments: Some(arguments), ..self }
    }

    fn add(&mut self, unknown: String) {
        if !self.unknown.contains(&unknown) {
            self.unknown.push(unknown);
        }
    }
    /// The resource at the end of a path of relationships.
    fn follow(&mut self, path: &[Atom]) -> Option<Resource> {
        match follow(self.resource, path) {
            Ok(resource) => Some(resource),
            Err(unknown) => {
                self.add(unknown);
                None
            }
        }
    }
    /// Looks at something from a related resource.
    fn within(&mut self, resource: Resource, look: impl FnOnce(&mut Self)) {
        self.parents.push(std::mem::replace(&mut self.resource, resource));
        look(self);
        self.resource = self.parents.pop().expect("it was just added");
    }
    fn field(&mut self, path: &[Atom], name: Atom) {
        let Some(resource) = self.follow(path) else { return };
        if !has_field(resource, name) && resource.relationship(name).is_none() {
            self.add(no_such(resource, name, "field", &field_names(resource)));
        }
    }

    fn look_at(&mut self, expr: &Expr) {
        expr.walk(&mut |expr| match expr {
            Expr::Value(value) => {
                self.value(value);
                false
            }
            Expr::Ref(reference) => {
                self.reference(reference);
                false
            }
            Expr::Template(template) => {
                self.template(template);
                false
            }
            Expr::UpsertConflict(RefField::Name(name)) => {
                self.attribute(*name);
                false
            }
            Expr::Parent(inner) => {
                self.parent(inner);
                false
            }
            Expr::Exists(exists) => {
                self.exists(exists);
                false
            }
            Expr::Call(call) => self.call(call),
            _ => true,
        });
    }
    /// Options such as `query: [filter: expr(..)]` have expressions inside of values.
    fn value(&mut self, value: &Value) {
        match value {
            Value::Expr(expr) => self.look_at(expr),
            Value::List(items) => items.iter().for_each(|item| self.value(item)),
            Value::Keyword(items) => items.iter().for_each(|(_, item)| self.value(item)),
            _ => {}
        }
    }
    fn reference(&mut self, reference: &Ref) {
        // What was resolved already exists, and combinations have names of their own.
        if let (RefField::Name(name), false) = (&reference.field, reference.combinations) {
            self.field(&reference.relationship_path, *name);
        }
    }
    fn attribute(&mut self, name: Atom) {
        if self.resource.attribute(name).is_none() {
            let names: Vec<Atom> = self.resource.attributes().iter().map(|a| a.name).collect();
            self.add(no_such(self.resource, name, "attribute", &names));
        }
    }
    fn template(&mut self, template: &Template) {
        match template {
            Template::Arg(name) => {
                let is_known = self.arguments.as_ref().is_none_or(|known| known.contains(name));
                if !is_known && !self.unknown_arguments.contains(name) {
                    self.unknown_arguments.push(*name);
                }
            }
            Template::Ref { path, name } => {
                let path: Option<Vec<Atom>> = path.iter().map(parts::name_of).collect();
                if let (Some(path), Some(name)) = (path, parts::name_of(name)) {
                    self.field(&path, name);
                }
            }
            Template::AtomicRef(name) => self.attribute(*name),
            _ => {}
        }
    }
    fn parent(&mut self, inner: &Expr) {
        // Without one, the expression belongs to something that is used in several places.
        if let Some(parent) = self.parents.pop() {
            let resource = std::mem::replace(&mut self.resource, parent);
            self.look_at(inner);
            self.parents.push(std::mem::replace(&mut self.resource, resource));
        }
    }
    fn exists(&mut self, exists: &Exists) {
        let related = match &exists.resource {
            Some(resource) => resource.try_get(),
            None => self.follow(&[&exists.at_path[..], &exists.path].concat()),
        };
        if let Some(related) = related {
            self.within(related, |names| names.look_at(&exists.expr));
        }
    }

    /// Whether the arguments still have to be looked at.
    fn call(&mut self, call: &Call) -> bool {
        if call.operator {
            return true;
        }
        match (call.name.as_str(), &call.args[..]) {
            ("parent", [inner]) => {
                self.parent(inner);
                false
            }
            ("upsert_conflict", [name]) => {
                if let Some(name) = parts::name_of(name) {
                    self.attribute(name);
                }
                false
            }
            ("exists", [target, rest @ ..]) => {
                if let Some(related) = self.target(&call.relationship_path, target) {
                    self.within(related, |names| rest.iter().for_each(|expr| names.look_at(expr)));
                }
                false
            }
            (
                "count" | "first" | "sum" | "list" | "max" | "min" | "avg" | "custom_aggregate",
                [target, options @ ..],
            ) => {
                if let Some(related) = self.target(&call.relationship_path, target) {
                    let named = call.named.iter().flatten().cloned();
                    let options = options.iter().filter_map(parts::keyword_items).flatten();
                    let options: Vec<(Atom, Expr)> = options.chain(named).collect();
                    self.within(related, |names| names.aggregate(&options));
                }
                false
            }
            (name, _) => {
                if let Some(resource) = self.follow(&call.relationship_path)
                    && !calculation_names(resource).contains(&call.name)
                    && !parts::is_function(resource, name)
                {
                    let calculations = calculation_names(resource);
                    self.add(no_such(
                        resource,
                        call.name,
                        "function or calculation",
                        &calculations,
                    ));
                }
                true
            }
        }
    }
    fn target(&mut self, at_path: &[Atom], target: &Expr) -> Option<Resource> {
        if let Some(resource) = parts::resource_of(target) {
            return resource.try_get();
        }
        // Anything else is an error of its own.
        let path = parts::path_of(target).ok()?;
        self.follow(&[at_path, &path].concat())
    }
    fn aggregate(&mut self, options: &[(Atom, Expr)]) {
        for (name, option) in options {
            match name.as_str() {
                "field" => {
                    if let Some(name) = parts::name_of(option) {
                        self.field(&[], name);
                    }
                }
                "filter" => self.look_at(option),
                "query" => {
                    let options = parts::keyword_items(option).unwrap_or_default();
                    let filters = options.iter().filter(|(name, _)| *name == "filter");
                    filters.for_each(|(_, filter)| self.look_at(filter));
                }
                _ => {}
            }
        }
    }
}

fn has_field(resource: Resource, name: Atom) -> bool {
    resource.attribute(name).is_some()
        || calculation_names(resource).contains(&name)
        || resource.aggregate(name).is_some()
}
/// Also of those whose type could not be found out, which can not be used.
fn calculation_names(resource: Resource) -> Vec<Atom> {
    resource.def().dsl.calculations.iter().map(|calculation| calculation.name).collect()
}
fn field_names(resource: Resource) -> Vec<Atom> {
    let calculations = calculation_names(resource);
    let aggregates = resource.aggregates().iter().map(|aggregate| aggregate.name);
    let relationships = resource.relationships().iter().map(|relationship| relationship.name);
    let attributes = resource.attributes().iter().map(|attribute| attribute.name);
    attributes.chain(calculations).chain(aggregates).chain(relationships).collect()
}
fn relationship_names(resource: Resource) -> Vec<Atom> {
    resource.relationships().iter().map(|relationship| relationship.name).collect()
}
fn action_names(resource: Resource) -> Vec<Atom> {
    resource.actions().iter().map(|action| action.name).collect()
}
fn follow(mut resource: Resource, path: &[Atom]) -> Result<Resource, String> {
    for name in path {
        let relationship = resource.relationship(*name).ok_or_else(|| {
            no_such(resource, *name, "relationship", &relationship_names(resource))
        })?;
        resource = relationship.try_destination().ok_or_else(|| {
            format!("the resource of the relationship `{name}` of `{resource:?}` does not exist")
        })?;
    }
    Ok(resource)
}
/// ``there is no field `ownr` on `Post`. Did you mean `owner`?``
fn no_such(resource: Resource, name: Atom, kind: &str, names: &[Atom]) -> String {
    let message = format!("there is no {kind} `{name}` on `{resource:?}`.");
    match similar(name, names) {
        Some(similar) => format!("{message} Did you mean `{similar}`?"),
        None => message,
    }
}
fn similar(name: Atom, names: &[Atom]) -> Option<Atom> {
    let scored = names.iter().map(|other| (jaro_distance(other, &name), *other));
    let best = scored.filter(|(score, _)| *score >= 0.8).max_by(|(a, _), (b, _)| a.total_cmp(b));
    best.map(|(_, name)| name)
}

// -------------------------------------------------------------------------------------- Places

const WRONG_NAME: &str = " has a wrong name: ";
impl Report {
    /// The warnings about names that do not exist, which make a rule that never applies.
    pub fn wrong_names(&self) -> impl Iterator<Item = &String> {
        self.warnings.iter().filter(|warning| warning.contains(WRONG_NAME))
    }
}

/// Where something was written, for its errors.
struct Place<'a> {
    path: Vec<&'a str>,
    /// Such as "The policy".
    what: String,
    location: Option<Location>,
}
impl Place<'_> {
    fn error(&self, resource: Resource, problem: &str, report: &mut Report) {
        let error = resource.error(&self.path, self.message(problem));
        if !report.errors.contains(&error) {
            report.error(error);
        }
    }
    fn warn(&self, resource: Resource, problem: &str, report: &mut Report) {
        let warning = resource.error(&self.path, self.message(problem)).to_string();
        if !report.warnings.contains(&warning) {
            report.warn(warning);
        }
    }
    fn message(&self, problem: &str) -> String {
        let place = self.location.map(|at| format!(" at {}:{}", at.file, at.line));
        format!("{}{}{WRONG_NAME}{problem}", self.what, place.unwrap_or_default())
    }
}

fn check(place: &Place, expr: &Expr, mut names: Names, resource: Resource, report: &mut Report) {
    names.look_at(expr);
    for unknown in &names.unknown {
        place.error(resource, unknown, report);
    }
    for argument in &names.unknown_arguments {
        let message = format!("there is no argument `{argument}`.");
        let known = names.arguments.as_deref().and_then(|known| similar(*argument, known));
        let hint = known.map(|known| format!(" Did you mean `{known}`?")).unwrap_or_default();
        place.warn(resource, &format!("{message}{hint}"), report);
    }
}

/// The expressions of the resource itself, its fields, relationships and actions.
pub(super) fn expressions(resource: Resource, report: &mut Report) {
    let place = |path: Vec<&'static str>, what: &str, location| Place {
        path,
        what: what.to_owned(),
        location,
    };
    if let Some(filter) = resource.base_filter() {
        let place = place(vec!["resource", "base_filter"], "The `base_filter`", None);
        check(&place, filter, Names::new(resource), resource, report);
    }
    for identity in resource.identities() {
        if let Some(condition) = &identity.where_ {
            let place = place(vec!["identities", identity.name.as_str()], "The identity", None);
            check(&place, condition, Names::new(resource), resource, report);
        }
    }
    for relationship in resource.relationships() {
        let destination = relationship.try_destination();
        if let (Some(filter), Some(destination)) = (&relationship.filter, destination) {
            let place = place(
                vec!["relationships", relationship.name.as_str()],
                "The filter of the relationship",
                None,
            );
            let names = Names::new(destination).inside_of(resource);
            check(&place, filter, names, resource, report);
        }
    }
    for calculation in &resource.def().dsl.calculations {
        // One with the type `:auto` was resolved, or has an error already.
        let is_known = resource.try_calculation(calculation.name).is_ok();
        if let (Some(expr), true) = (auto_types::expression_of(calculation), is_known) {
            let place = place(
                vec!["calculations", calculation.name.as_str()],
                "The calculation",
                calculation.location,
            );
            let arguments = calculation.arguments.iter().map(|argument| argument.name).collect();
            let names = Names::new(resource).with_arguments(arguments);
            check(&place, &expr, names, resource, report);
        }
    }
    for aggregate in resource.aggregates() {
        let related = match &aggregate.target {
            AggregateTarget::Relationship(path) => resource.related(path),
            AggregateTarget::Resource(resource) => resource.try_get(),
        };
        if let (Some(filter), Some(related)) = (&aggregate.filter, related) {
            let path = vec!["aggregates", aggregate.name.as_str()];
            let place = place(path, "The filter of the aggregate", None);
            check(&place, filter, Names::new(related).inside_of(resource), resource, report);
        }
    }
    for action in resource.actions() {
        let expressions = [
            (&action.filter, "The filter of the action"),
            (&action.upsert_condition, "The `upsert_condition` of the action"),
        ];
        for (expr, what) in expressions {
            if let Some(expr) = expr {
                let place = place(vec!["actions", action.name.as_str()], what, action.location);
                // There is another verifier for its arguments.
                check(&place, expr, Names::new(resource), resource, report);
            }
        }
    }
}

/// What validations, changes and preparations refer to.
pub(super) fn steps(resource: Resource, report: &mut Report) {
    for_each_place(resource, &mut |path, arguments, step| {
        let (name, opts, what, location) = match step {
            StepRef::Validation(validation, location) => {
                for_each_leaf(validation, &mut |name, opts| {
                    let place =
                        Place { path: path.to_vec(), what: "The validation".into(), location };
                    validation_names(resource, &place, arguments, name, opts, report);
                });
                return;
            }
            StepRef::Change(def) => {
                (def.change.name(), def.change.opts(), "The change", def.location)
            }
            StepRef::Preparation(def) => {
                (def.preparation.name(), def.preparation.opts(), "The preparation", def.location)
            }
        };
        let place = Place { path: path.to_vec(), what: what.into(), location };
        change_names(resource, &place, arguments, name, &opts, report);
    });
}
/// A validation, change or preparation, and where it was written.
pub(super) enum StepRef<'a> {
    Validation(&'a dyn validation::Validation, Option<Location>),
    Change(&'a ChangeDef),
    Preparation(&'a PreparationDef),
}

fn validation_names(
    resource: Resource,
    place: &Place,
    arguments: &[Atom],
    name: Atom,
    opts: &crate::Keyword,
    report: &mut Report,
) {
    let Some(kind) = name.as_str().strip_prefix("Ash.Resource.Validation.") else { return };
    let options: &[&str] = match kind {
        "AttributesPresent" | "Required" => &["attributes"],
        "Compare" | "Match" | "ByteSize" | "StringLength" | "OneOf" => &["attribute"],
        "Changing" => &["field"],
        "Confirm" => &["field", "confirmation"],
        "ActionIs" => {
            return unknown_actions(resource, place, &named(opts, "action"), report);
        }
        "Expression" => {
            for option in ["condition", "error_expr"] {
                if let Some(Value::Expr(expr)) = opts.get(option) {
                    let names = Names::new(resource).with_arguments(arguments.to_vec());
                    check(place, expr, names, resource, report);
                }
            }
            return;
        }
        // `attribute_equals` and the like have a verifier of their own.
        _ => return,
    };
    for name in options.iter().flat_map(|option| named(opts, option)) {
        let is_known = resource.attribute(name).is_some()
            || resource.relationship(name).is_some()
            || arguments.contains(&name);
        if !is_known {
            let names: Vec<Atom> =
                field_names(resource).into_iter().chain(arguments.to_vec()).collect();
            place.error(
                resource,
                &no_such(resource, name, "attribute or argument", &names),
                report,
            );
        }
    }
}
/// The names in an option, which can be one or a list.
fn named(opts: &crate::Keyword, option: &str) -> Vec<Atom> {
    match opts.get(option) {
        Some(Value::Atom(name)) => vec![*name],
        Some(Value::List(names)) => names.iter().filter_map(Value::as_atom).collect(),
        _ => vec![],
    }
}

fn change_names(
    resource: Resource,
    place: &Place,
    arguments: &[Atom],
    name: Atom,
    opts: &crate::Keyword,
    report: &mut Report,
) {
    let attributes = || resource.attributes().iter().map(|a| a.name).collect::<Vec<_>>();
    let kind = name.as_str().strip_prefix("Ash.Resource.Change.").unwrap_or_default();
    match kind {
        "SetAttribute" | "Atomic" | "AtomicSet" | "Increment" | "OptimisticLock"
        | "UpdateChange" => {
            for name in named(opts, "attribute") {
                if resource.attribute(name).is_none() {
                    let unknown = no_such(resource, name, "attribute", &attributes());
                    place.error(resource, &unknown, report);
                }
            }
        }
        // Without the attribute, there is nothing that it prevents.
        "PreventChange" => {
            for name in named(opts, "field") {
                if resource.attribute(name).is_none() {
                    let unknown = no_such(resource, name, "attribute", &attributes());
                    place.warn(resource, &unknown, report);
                }
            }
        }
        "RelateActor" => {
            for name in named(opts, "relationship") {
                if let Err(unknown) = follow(resource, &[name]) {
                    place.error(resource, &unknown, report);
                }
            }
        }
        _ => {}
    }
    let is_built_in = !kind.is_empty() || name.as_str() == "Ash.Resource.Preparation.Build";
    let options = opts.get_keyword("options").and_then(|options| options.get("filter"));
    let options = ["expr", "amount", "overflow_limit", "filter", "value"]
        .iter()
        .filter_map(|option| opts.get(*option))
        .chain(options);
    for expr in options.filter_map(Value::as_expr).filter(|_| is_built_in) {
        let names = Names::new(resource).with_arguments(arguments.to_vec());
        check(place, expr, names, resource, report);
    }
}
fn unknown_actions(resource: Resource, place: &Place, names: &[Atom], report: &mut Report) {
    for name in names.iter().filter(|name| resource.action(**name).is_none()) {
        let unknown = no_such(resource, *name, "action", &action_names(resource));
        place.warn(resource, &format!("{unknown} {NEVER}"), report);
    }
}
/// What a wrong name does that is not an error.
const NEVER: &str = "Without it, this never applies.";

// ------------------------------------------------------------------------------------ Policies

/// The policies of the resource, its field policies, and those of its domain.
pub(super) fn policies(resource: Resource, report: &mut Report) {
    let dsl = &resource.def().dsl.policies;
    let arguments: Vec<Atom> = resource
        .actions()
        .iter()
        .flat_map(|action| action.arguments.iter().map(|argument| argument.name))
        .collect();
    let mut check_all =
        |place: &Place, condition: &[CheckRef], checks: &[PolicyCheck], own: bool| {
            for check in condition.iter().chain(checks.iter().map(|check| &check.check)) {
                check_names(resource, place, &arguments, check, own, report);
            }
        };
    for policy in dsl.resolve() {
        let place = policy_place("The policy", "policies", &policy.description, policy.location);
        check_all(&place, &policy.condition, &policy.checks, true);
    }
    for policy in &dsl.field_policies {
        let place = policy_place("The field policy", "field_policies", &policy.description, None);
        check_all(&place, &policy.condition, &policy.checks, true);
    }
    let is_protected =
        resource.authorizers().iter().any(|a| a.name() == super::extensions::POLICY_AUTHORIZER);
    let Some(domain) = resource.domain().filter(|_| is_protected) else { return };
    for policy in domain.dsl.policies.resolve() {
        let is_about_another = |check: &CheckRef| {
            check.downcast::<ResourceIs>().is_some_and(|check| {
                !check.resources.iter().filter_map(ResourceRef::try_get).any(|r| r == resource)
            })
        };
        if !policy.condition.iter().any(is_about_another) {
            let place = policy_place(
                "A policy of the domain",
                "policies",
                &policy.description,
                policy.location,
            );
            check_all(&place, &policy.condition, &policy.checks, false);
        }
    }
}
fn policy_place(
    what: &str,
    section: &'static str,
    description: &Option<String>,
    location: Option<Location>,
) -> Place<'static> {
    let what = match description {
        Some(description) => format!("{what} \"{}\"", description.trim()),
        None => what.to_owned(),
    };
    Place { path: vec![section], what, location }
}

/// `own` is whether the policy is that of the resource. One of the domain names what only some of its
/// resources have.
fn check_names(
    resource: Resource,
    place: &Place,
    arguments: &[Atom],
    check: &CheckRef,
    own: bool,
    report: &mut Report,
) {
    if let Some(expression) = check.downcast::<ExpressionCheck>() {
        let mut names = Names::new(resource);
        if own {
            names = names.with_arguments(arguments.to_vec());
        }
        self::check(place, &expression.expr, names, resource, report);
    }
    // These fail when they are used.
    let path = (check.downcast::<RelatesToActorVia>().map(|c| c.relationship_path.clone()))
        .or_else(|| check.downcast::<CanRead>().map(|c| c.relationship_path.clone()))
        .or_else(|| check.downcast::<RelatingToActor>().map(|c| vec![c.relationship]));
    if let Some(Err(unknown)) = path.map(|path| follow(resource, &path)) {
        place.error(resource, &unknown, report);
    }
    if !own {
        return;
    }

    // And these never pass, without saying why.
    if let Some(check) = check.downcast::<ActionName>() {
        unknown_actions(resource, place, &check.names, report);
    }
    let mut missing = |resource: Resource, name: Atom, kind: &str, names: Vec<Atom>| {
        if !names.contains(&name) {
            let unknown = no_such(resource, name, kind, &names);
            place.warn(resource, &format!("{unknown} {NEVER}"), report);
        }
    };
    let attributes = || resource.attributes().iter().map(|a| a.name).collect::<Vec<_>>();
    if let Some(check) = check.downcast::<Selecting>() {
        missing(resource, check.attribute, "attribute", attributes());
    } else if let Some(check) = check.downcast::<Loading>() {
        missing(resource, check.field, "field", field_names(resource));
    } else if let Some(check) = check.downcast::<ChangingAttributes>() {
        for (name, _) in check.changing.iter() {
            missing(resource, *name, "attribute", attributes());
        }
    } else if let Some(check) = check.downcast::<ChangingRelationships>() {
        for name in &check.relationships {
            missing(resource, *name, "relationship", relationship_names(resource));
        }
    } else if let Some(check) = check.downcast::<FilteringOn>() {
        match follow(resource, &check.path) {
            Ok(related) => missing(related, check.field, "field", field_names(related)),
            Err(unknown) => place.warn(resource, &format!("{unknown} {NEVER}"), report),
        }
    }
}

/// Actions in the policies of a domain that none of its resources has.
pub(crate) fn actions_of_domain(domain: Domain, report: &mut Report) {
    let names: Vec<Atom> = domain.resources().iter().copied().flat_map(action_names).collect();
    for policy in domain.dsl.policies.resolve() {
        let checks = policy.checks.iter().map(|check| &check.check);
        for check in policy.condition.iter().chain(checks) {
            let Some(check) = check.downcast::<ActionName>() else { continue };
            for name in check.names.iter().filter(|name| !names.contains(name)) {
                let place =
                    policy_place("The policy", "policies", &policy.description, policy.location);
                let hint = similar(*name, &names).map(|name| format!(" Did you mean `{name}`?"));
                let problem = format!(
                    "no resource of the domain has the action `{name}`.{} {NEVER}",
                    hint.unwrap_or_default()
                );
                let message = format!("[{domain:?}]\npolicies:\n  {}", place.message(&problem));
                if !report.warnings.contains(&message) {
                    report.warn(message);
                }
            }
        }
    }
}
