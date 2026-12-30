//! The built in checks (`Ash.Policy.Check.Builtins`).
//!
//! They can be used as conditions of policies, and with `authorize_if` and its siblings.

use super::authorizer::PolicyState;
use super::check::{CheckRef, FilterCheck, SimpleCheck, filter_check, simple_check};
use crate::can::{Altered, Authorization, Checkable};
use crate::changeset::{Changeset, OnLookup, PrivateContext};
use crate::config::LogLevel;
use crate::expr::{Expr, Ref, RefField, Template};
use crate::resource::{ActionType, Relationship, RelationshipType};
use crate::signals::SignalsRef;
use crate::{
    Action, AshError, Atom, Domain, ErrorKind, Keyword, Map, Opts, Query, Resource, ResourceRef,
    Result, Subject, Value, atom, kw,
};
use ash_sat::Expression;
use std::cell::RefCell;
use std::sync::Arc;

type CheckExpression = Expression<CheckRef>;

// -------------------------------------------------------------------------------------- Static

/// Always passes. Useful to allow everything that no check before it forbids:
///
/// ```
/// use ash::prelude::*;
///
/// resource! {
///     pub Post, domain: Blog, authorizers: [PolicyAuthorizer];
///     policies {
///         policy action_type(:read) {
///             forbid_if actor_attribute_equals(:disabled, true)
///             authorize_if always()
///         }
///     }
///     // ..
/// #   attributes { uuid_primary_key :id }
/// #   actions { defaults [:read] }
/// }
/// # domain! { pub Blog; resources { resource Post } }
///
/// # fn main() -> ash::Result<()> {
/// assert!(ash::can((Post, "read"), map! { disabled: false }, ())?);
/// assert!(!ash::can((Post, "read"), map! { disabled: true }, ())?);
/// # Ok(())
/// # }
/// ```
pub fn always() -> CheckRef {
    simple_check(Static { result: true })
}
/// Never passes.
pub fn never() -> CheckRef {
    simple_check(Static { result: false })
}
/// A check with a fixed result.
pub struct Static {
    pub result: bool,
}
impl SimpleCheck for Static {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.Static")
    }
    fn opts(&self) -> Keyword {
        kw! { result: self.result }
    }
    fn describe(&self) -> String {
        format!("always {}", self.result)
    }
    fn matches(&self, _actor: &Value, _state: &PolicyState) -> Result<bool> {
        Ok(self.result)
    }
    fn simplify(&self, _this: &CheckRef, _resource: Resource) -> CheckExpression {
        Expression::Const(self.result)
    }
}

// ------------------------------------------------------------------------------------- Actions

/// Passes when the action has one of the names.
pub fn action(names: Vec<Atom>) -> CheckRef {
    simple_check(ActionName { names })
}
pub struct ActionName {
    pub names: Vec<Atom>,
}
impl ActionName {
    fn types(&self, resource: Resource) -> Vec<ActionType> {
        self.names.iter().filter_map(|name| resource.action(*name)).map(|a| a.type_).collect()
    }
}
fn describe_one_of<T: std::fmt::Debug>(what: &str, values: &[T]) -> String {
    match values {
        [value] => format!("{what} == {value:?}"),
        values => format!("{what} in {values:?}"),
    }
}
/// A check for several values is one of several checks for a single value.
fn split<T: Copy>(this: &CheckRef, values: &[T], check: impl Fn(T) -> CheckRef) -> CheckExpression {
    match values {
        [_] => Expression::Variable(this.clone()),
        values => {
            Expression::any(values.iter().map(|v| Expression::Variable(this.replace(check(*v)))))
        }
    }
}
fn disjoint<T: PartialEq>(left: &[T], right: &[T]) -> bool {
    !left.is_empty() && !right.is_empty() && !left.iter().any(|l| right.contains(l))
}
impl SimpleCheck for ActionName {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.Action")
    }
    fn opts(&self) -> Keyword {
        kw! { action: Value::list(self.names.iter().copied()) }
    }
    fn describe(&self) -> String {
        describe_one_of("action", &self.names)
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        Ok(self.names.contains(&state.action.name))
    }
    fn simplify(&self, this: &CheckRef, _resource: Resource) -> CheckExpression {
        split(this, &self.names, |name| action(vec![name]))
    }
    fn conflicts(&self, _this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        if let Some(other) = other.downcast::<ActionName>() {
            disjoint(&self.names, &other.names)
        } else if let Some(other) = other.downcast::<ActionTypeIs>() {
            disjoint(&self.types(resource), &other.types)
        } else {
            false
        }
    }
    fn implies(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        match other.downcast::<ActionTypeIs>() {
            Some(other) => {
                let types = self.types(resource);
                !types.is_empty() && types.iter().all(|t| other.types.contains(t))
            }
            None => this == other,
        }
    }
}

/// Passes when the action has one of the types: `:create`, `:read`, `:update`, `:destroy`, or
/// `:action` for generic actions.
pub fn action_type(types: Vec<Atom>) -> CheckRef {
    let parse = |name: &Atom| -> Option<ActionType> {
        [
            ActionType::Create,
            ActionType::Read,
            ActionType::Update,
            ActionType::Destroy,
            ActionType::Action,
        ]
        .into_iter()
        .find(|t| t.as_str() == name.as_str())
    };
    simple_check(ActionTypeIs {
        types: types.iter().filter_map(parse).collect(),
        invalid: types.iter().copied().find(|name| parse(name).is_none()),
    })
}
pub struct ActionTypeIs {
    pub types: Vec<ActionType>,
    /// Something that is not a type of action, which is an error when a resource uses the check.
    invalid: Option<Atom>,
}
impl ActionTypeIs {
    fn names(&self) -> Vec<Atom> {
        self.types.iter().map(ActionType::as_atom).collect()
    }
}
impl SimpleCheck for ActionTypeIs {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.ActionType")
    }
    fn opts(&self) -> Keyword {
        kw! { type: Value::list(self.names()) }
    }
    fn init(&self) -> Result<()> {
        match self.invalid {
            None => Ok(()),
            Some(name) => Err(AshError::framework(format!("Invalid action type: {name:?}"))),
        }
    }
    fn describe(&self) -> String {
        describe_one_of("action.type", &self.names())
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        Ok(self.types.contains(&state.action.type_))
    }
    fn simplify(&self, this: &CheckRef, _resource: Resource) -> CheckExpression {
        split(this, &self.types, |type_| {
            simple_check(ActionTypeIs { types: vec![type_], invalid: None })
        })
    }
    fn conflicts(&self, _this: &CheckRef, other: &CheckRef, _resource: Resource) -> bool {
        other.downcast::<ActionTypeIs>().is_some_and(|other| disjoint(&self.types, &other.types))
    }
}

/// Passes when the action is private (`public?: false`).
pub fn private_action() -> CheckRef {
    simple_check(PrivateAction)
}
pub struct PrivateAction;
impl SimpleCheck for PrivateAction {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.PrivateAction")
    }
    fn describe(&self) -> String {
        "action is private (public?: false)".into()
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        Ok(!state.action.public)
    }
}

/// The result of checks that only depend on the action.
pub(super) fn decide_for_action(check: &CheckRef, action: &Action) -> Option<bool> {
    if let Some(check) = check.downcast::<ActionName>() {
        Some(check.names.contains(&action.name))
    } else if let Some(check) = check.downcast::<ActionTypeIs>() {
        Some(check.types.contains(&action.type_))
    } else {
        check.downcast::<PrivateAction>().map(|_| !action.public)
    }
}
/// Whether [`super::Check::simplify`] of a check is known not to depend on anything, because it is
/// one of these.
pub(super) fn has_fixed_simplification(check: &CheckRef) -> bool {
    check.downcast::<Static>().is_some()
        || check.downcast::<ActorAbsent>().is_some()
        || check.downcast::<ActionName>().is_some()
        || check.downcast::<ActionTypeIs>().is_some()
}
/// The solver decides cheap and general checks first.
pub(super) fn priority(check: &CheckRef) -> usize {
    [
        "Ash.Policy.Check.Static",
        "Ash.Policy.Check.Action",
        "Ash.Policy.Check.ActionType",
        "Ash.Policy.Check.PrivateAction",
        "Ash.Policy.Check.ActorAbsent",
        "Ash.Policy.Check.ActorPresent",
    ]
    .iter()
    .position(|name| check.key().name == *name)
    .unwrap_or(1_000)
}

/// Passes for loads on a record that was just created with the given action, such as the ones that
/// `load` does.
pub fn just_created_with_action(name: impl Into<Atom>) -> CheckRef {
    context_equals(vec![atom!("private"), atom!("just_created_by_action")], name.into())
}

/// Passes when the resource is one of the given ones. For policies of a domain.
pub fn resource(resources: Vec<ResourceRef>) -> CheckRef {
    simple_check(ResourceIs { resources })
}
pub struct ResourceIs {
    pub resources: Vec<ResourceRef>,
}
impl SimpleCheck for ResourceIs {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.Resource")
    }
    fn opts(&self) -> Keyword {
        kw! { resource: Value::list(self.resources.iter().map(ResourceRef::get)) }
    }
    fn describe(&self) -> String {
        match &self.resources[..] {
            [resource] => format!("resource == {resource:?}"),
            resources => format!("resource in {resources:?}"),
        }
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        Ok(self.resources.iter().any(|r| r.get() == state.resource))
    }
}

// --------------------------------------------------------------------------------------- Actor

/// Passes when there is an actor.
pub fn actor_present() -> CheckRef {
    simple_check(ActorPresent)
}
pub struct ActorPresent;
impl SimpleCheck for ActorPresent {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.ActorPresent")
    }
    fn describe(&self) -> String {
        "actor is present".into()
    }
    fn matches(&self, actor: &Value, _state: &PolicyState) -> Result<bool> {
        Ok(!actor.is_nil())
    }
}

/// Passes when there is no actor.
pub fn actor_absent() -> CheckRef {
    simple_check(ActorAbsent)
}
pub struct ActorAbsent;
impl SimpleCheck for ActorAbsent {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.ActorAbsent")
    }
    fn describe(&self) -> String {
        "actor is not present".into()
    }
    fn matches(&self, actor: &Value, _state: &PolicyState) -> Result<bool> {
        Ok(actor.is_nil())
    }
    fn simplify(&self, this: &CheckRef, _resource: Resource) -> CheckExpression {
        Expression::Variable(this.replace(actor_present())).not()
    }
    fn conflicts(&self, _this: &CheckRef, other: &CheckRef, _resource: Resource) -> bool {
        other.downcast::<ActorPresent>().is_some()
    }
}

/// Passes when the field of the actor has the value. Never passes when the actor does not have the
/// field at all.
pub fn actor_attribute_equals(attribute: impl Into<Atom>, value: impl Into<Expr>) -> CheckRef {
    simple_check(ActorAttributeEquals { attribute: attribute.into(), value: plain(value.into()) })
}
/// The value of an argument that can be written as an expression.
fn plain(expr: Expr) -> Value {
    expr.to_value().unwrap_or_else(|| Value::expr(expr))
}
pub struct ActorAttributeEquals {
    pub attribute: Atom,
    pub value: Value,
}
impl SimpleCheck for ActorAttributeEquals {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.ActorAttributeEquals")
    }
    fn opts(&self) -> Keyword {
        kw! { attribute: self.attribute, value: self.value.clone() }
    }
    fn describe(&self) -> String {
        format!("actor.{} == {:?}", self.attribute, self.value)
    }
    fn matches(&self, actor: &Value, _state: &PolicyState) -> Result<bool> {
        match actor.get_field(self.attribute) {
            Some(value) => crate::comparable::try_equal(value, &self.value),
            None => Ok(false),
        }
    }
    fn conflicts(&self, _this: &CheckRef, other: &CheckRef, _resource: Resource) -> bool {
        other.downcast::<ActorAbsent>().is_some()
    }
    fn implies(&self, this: &CheckRef, other: &CheckRef, _resource: Resource) -> bool {
        this == other || other.downcast::<ActorPresent>().is_some()
    }
}

// ------------------------------------------------------------------------------------- Request

/// Passes when a value in the context of the request equals the given one. `key` is a path.
///
/// The context is not shared with other queries, such as loads, except for its `shared` key.
pub fn context_equals(key: Vec<Atom>, value: impl Into<Expr>) -> CheckRef {
    simple_check(ContextEquals { key, value: plain(value.into()) })
}
pub struct ContextEquals {
    pub key: Vec<Atom>,
    pub value: Value,
}
impl SimpleCheck for ContextEquals {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.ContextEquals")
    }
    fn opts(&self) -> Keyword {
        kw! { key: Value::list(self.key.iter().copied()), value: self.value.clone() }
    }
    fn describe(&self) -> String {
        match &self.key[..] {
            [key] => format!("query_or_changeset.context[{key:?}] == {:?}", self.value),
            path => {
                let path: String = path.iter().map(|key| format!("[{key:?}]")).collect();
                format!("query_or_changeset{path} == {:?}", self.value)
            }
        }
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        let segments = |path: &[Atom]| path.iter().map(|k| Value::Atom(*k)).collect::<Vec<_>>();
        let value = match &self.key[..] {
            [first, rest @ ..] if *first == "private" => {
                let private = state.subject().map(|s| private_values(s.as_ref().private()));
                Value::map(private.unwrap_or_default()).get_path(&segments(rest))
            }
            path => {
                let value = Value::map(state.context.clone()).get_path(&segments(path));
                let private = || {
                    let private = state.subject()?.as_ref().private();
                    let (first, rest) = path.split_first()?;
                    Some(private.context_value(first.as_str())?.get_path(&segments(rest)))
                };
                if value.is_nil() { private().unwrap_or(Value::Nil) } else { value }
            }
        };
        Ok(value.loose_eq(&self.value))
    }
}
/// The part of the context that Ash manages, under the names it has in Elixir.
fn private_values(private: &PrivateContext) -> Map {
    private
        .extra
        .clone()
        .with("actor", private.actor.clone())
        .with("authorize?", private.authorize)
        .with("pre_flight_authorization?", private.pre_flight_authorization)
        .with("internal?", private.internal)
        .with("upsert?", private.upsert)
        .with("just_created_by_action", private.just_created_by_action)
}

/// Passes when the action runs through the relationship of `source`: when it is loaded, managed,
/// aggregated or filtered on.
pub fn accessing_from(source: impl Into<ResourceRef>, relationship: impl Into<Atom>) -> CheckRef {
    simple_check(AccessingFrom { source: source.into(), relationship: relationship.into() })
}
pub struct AccessingFrom {
    pub source: ResourceRef,
    pub relationship: Atom,
}
impl SimpleCheck for AccessingFrom {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.AccessingFrom")
    }
    fn opts(&self) -> Keyword {
        kw! { source: self.source.get(), relationship: self.relationship }
    }
    fn describe(&self) -> String {
        format!("accessing from {:?}.{}", self.source, self.relationship)
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        let private = match (state.changeset(), state.query()) {
            (Some(changeset), _) => &changeset.private,
            (_, Some(query)) => &query.private,
            _ => return Ok(false),
        };
        Ok(private
            .accessing_from
            .is_some_and(|(source, name)| source == self.source.get() && name == self.relationship))
    }
}

/// Passes when the action is run by a listener of the signal. In a read policy it passes for every
/// record.
pub fn signal_in(signal_module: SignalsRef, signal: impl Into<Atom>) -> CheckRef {
    simple_check(SignalIn { signal_module, signal: signal.into() })
}
pub struct SignalIn {
    pub signal_module: SignalsRef,
    pub signal: Atom,
}
impl SimpleCheck for SignalIn {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.SignalIn")
    }
    fn opts(&self) -> Keyword {
        kw! { signal_module: self.signal_module.name(), signal: self.signal }
    }
    fn describe(&self) -> String {
        format!("listening to {:?}.{}", self.signal_module, self.signal)
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        let path = state.context.get_atom("signal_path");
        let Some(latest) = path.and_then(Value::as_list).and_then(<[Value]>::first) else {
            return Ok(false);
        };
        let is = |field: &str, name: Atom| latest.field(field).as_text() == Some(name.as_str());
        Ok(is("signal_module", self.signal_module.name()) && is("signal", self.signal))
    }
}

/// Passes when the function returns true.
pub fn matches<R: IntoMatch>(
    description: impl Into<String>,
    function: impl Fn(&Value, &PolicyState) -> R + Send + Sync + 'static,
) -> CheckRef {
    simple_check(Matches {
        description: description.into(),
        function: Arc::new(move |actor, state| function(actor, state).into_match()),
        identity: Value::opaque(()),
    })
}
/// What a function given to [`matches()`] can return.
pub trait IntoMatch {
    fn into_match(self) -> Result<bool>;
}
impl IntoMatch for bool {
    fn into_match(self) -> Result<bool> {
        Ok(self)
    }
}
impl IntoMatch for Result<bool> {
    fn into_match(self) -> Result<bool> {
        self
    }
}
struct Matches {
    description: String,
    function: Arc<dyn Fn(&Value, &PolicyState) -> Result<bool> + Send + Sync>,
    /// Tells apart checks with the same description.
    identity: Value,
}
impl SimpleCheck for Matches {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.Matches")
    }
    fn opts(&self) -> Keyword {
        kw! { description: self.description.as_str(), func: self.identity.clone() }
    }
    fn describe(&self) -> String {
        self.description.clone()
    }
    fn matches(&self, actor: &Value, state: &PolicyState) -> Result<bool> {
        (self.function)(actor, state)
    }
}

// ----------------------------------------------------------------------------- Queries and loads

/// Passes when the filter of the query refers to the field, at the relationship path.
///
/// Prefer arguments, and policies on whether they are set: the filter of a query is not all that
/// can reveal a value.
pub fn filtering_on(path: Option<Vec<Atom>>, field: impl Into<Atom>) -> CheckRef {
    simple_check(FilteringOn { path: path.unwrap_or_default(), field: field.into() })
}
pub struct FilteringOn {
    pub path: Vec<Atom>,
    pub field: Atom,
}
impl SimpleCheck for FilteringOn {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.FilteringOn")
    }
    fn opts(&self) -> Keyword {
        kw! { path: Value::list(self.path.iter().copied()), field: self.field }
    }
    fn describe(&self) -> String {
        let path: Vec<&str> =
            self.path.iter().chain(std::iter::once(&self.field)).map(Atom::as_str).collect();
        format!("filtering on {}", path.join("."))
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        let filter = state.query().and_then(|q| q.filter.as_ref());
        let Some(expression) = filter.and_then(|f| f.expression.as_ref()) else {
            return Ok(false);
        };
        Ok(crate::filter::list_refs(expression, false, false)
            .iter()
            .any(|r| r.relationship_path == self.path && r.name() == self.field))
    }
}

/// Passes when the field is selected. Does not say anything about filters on the field.
pub fn selecting(attribute: impl Into<Atom>) -> CheckRef {
    simple_check(Selecting { attribute: attribute.into() })
}
pub struct Selecting {
    pub attribute: Atom,
}
impl SimpleCheck for Selecting {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.Selecting")
    }
    fn opts(&self) -> Keyword {
        kw! { attribute: self.attribute }
    }
    fn describe(&self) -> String {
        format!("selecting {}", self.attribute)
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        Ok(match (state.changeset(), state.query()) {
            (Some(changeset), _) => changeset.selecting(self.attribute),
            (_, Some(query)) => query.selecting(self.attribute),
            _ => false,
        })
    }
}

/// Passes when the field or relationship is loaded. Prefer field policies.
pub fn loading(field: impl Into<Atom>) -> CheckRef {
    simple_check(Loading { field: field.into() })
}
pub struct Loading {
    pub field: Atom,
}
impl SimpleCheck for Loading {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.Loading")
    }
    fn opts(&self) -> Keyword {
        kw! { field: self.field }
    }
    fn describe(&self) -> String {
        format!("loading {}", self.field)
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        crate::config::log(
            LogLevel::Warn,
            "`loading/1` check is deprecated! Use field policies to secure field access instead.",
        );
        let path = [self.field.as_str()];
        Ok(match (state.query(), state.changeset()) {
            (Some(query), _) => query.loading(&path),
            (_, Some(changeset)) => changeset.loading(&path),
            _ => false,
        })
    }
}

// ------------------------------------------------------------------------------------- Changes

/// Passes when all of the attributes are changing: `[:title, status: [from: :open, to: :closed]]`.
/// `from` is the value before the change, and `to` the one after it.
pub fn changing_attributes(changing: Keyword) -> CheckRef {
    filter_check(ChangingAttributes { changing })
}
pub struct ChangingAttributes {
    /// The options of each attribute are a keyword list with `from` and `to`.
    pub changing: Keyword,
}
impl ChangingAttributes {
    fn conditions(&self) -> impl Iterator<Item = (Atom, &Keyword)> {
        static NONE: Keyword = Keyword(vec![]);
        self.changing.iter().map(|(name, opts)| (*name, opts.as_keyword().unwrap_or(&NONE)))
    }
}
fn is_value(expr: Expr, value: &Value) -> Expr {
    if value.is_nil() { Expr::call("is_nil", vec![expr]) } else { expr.eq(value) }
}
fn both(left: Expr, right: Expr) -> Expr {
    if left.is_true() { right } else { left.and(right) }
}
impl FilterCheck for ChangingAttributes {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.ChangingAttributes")
    }
    fn opts(&self) -> Keyword {
        kw! { changing: self.changing.clone() }
    }
    fn describe(&self) -> Option<String> {
        let attributes: Vec<String> = self
            .conditions()
            .map(|(name, opts)| {
                let opts: Vec<String> = opts.iter().map(|(k, v)| format!("{k} {v:?}")).collect();
                format!("{name} {}", opts.join(", "))
            })
            .collect();
        Some(format!("changing {}", attributes.join(" and ")))
    }
    fn filter(&self, _actor: &Value, state: &PolicyState) -> Result<Expr> {
        let Some(changeset) = state.changeset() else { return Ok(false.into()) };
        let mut filter = Expr::from(true);
        for (attribute, opts) in self.conditions() {
            let (from, to) = (opts.get("from"), opts.get("to"));
            if from.is_some() && changeset.action_type == ActionType::Create
                || !changeset.changing_attribute(attribute)
            {
                return Ok(false.into());
            }
            if let Some(from) = from {
                filter = both(filter, is_value(Expr::field(attribute), from));
            }
            if let Some(to) = to {
                filter = both(filter, is_value(Expr::atomic_ref(attribute), to));
            }
        }
        Ok(filter)
    }
}

/// Passes when the relationship is changing.
pub fn changing_relationship(relationship: impl Into<Atom>) -> CheckRef {
    changing_relationships(vec![relationship.into()])
}
/// Passes when any of the relationships is changing.
pub fn changing_relationships(relationships: Vec<Atom>) -> CheckRef {
    simple_check(ChangingRelationships { relationships })
}
pub struct ChangingRelationships {
    pub relationships: Vec<Atom>,
}
impl SimpleCheck for ChangingRelationships {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.ChangingRelationships")
    }
    fn opts(&self) -> Keyword {
        kw! { relationships: Value::list(self.relationships.iter().copied()) }
    }
    fn describe(&self) -> String {
        match &self.relationships[..] {
            [relationship] => format!("changing relationship: {relationship}"),
            relationships => {
                let names: Vec<&str> = relationships.iter().map(Atom::as_str).collect();
                format!("changing any of {} relationships", names.join(","))
            }
        }
    }
    fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
        Ok(state
            .changeset()
            .is_some_and(|c| self.relationships.iter().any(|r| c.changing_relationship(*r))))
    }
}

/// Passes when a `belongs_to` relationship is changed to the actor: by its source attribute, or by
/// managing the relationship with `on_lookup: :relate` and a single input.
pub fn relating_to_actor(relationship: impl Into<Atom>) -> CheckRef {
    filter_check(RelatingToActor { relationship: relationship.into() })
}
pub struct RelatingToActor {
    pub relationship: Atom,
}
impl FilterCheck for RelatingToActor {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.RelatingToActor")
    }
    fn opts(&self) -> Keyword {
        kw! { relationship: self.relationship }
    }
    fn describe(&self) -> Option<String> {
        Some(format!("relating this.{} to the actor", self.relationship))
    }
    fn filter(&self, actor: &Value, state: &PolicyState) -> Result<Expr> {
        let Some(changeset) = state.changeset().filter(|_| !actor.is_nil()) else {
            return Ok(false.into());
        };
        let relationship =
            relationship(changeset.resource, self.relationship, "relating_to_actor")?;
        let wanted = actor.field(relationship.destination_attribute());
        if wanted.is_nil() {
            return Ok(false.into());
        }
        if relationship.type_ != RelationshipType::BelongsTo {
            return Err(AshError::framework(
                "Can only use `belongs_to` relationships in relating_to_actor checks",
            ));
        }
        let attribute = relationship.source_attribute();
        if !changeset.changing_attribute(attribute) {
            return Ok(relates_through_input(relationship, changeset, actor).into());
        }
        let creates = changeset.action_type == ActionType::Create;
        let atomic = changeset.atomics.iter().any(|(name, _)| *name == attribute);
        let is_wanted = match changeset.fetch_change(attribute) {
            _ if atomic && !creates => true,
            Some(value) => value.loose_eq(&wanted),
            None if creates => false,
            None => changeset.get_data(attribute).loose_eq(&wanted),
        };
        Ok(if atomic && is_wanted {
            Expr::atomic_ref(attribute).eq(wanted)
        } else {
            is_wanted.into()
        })
    }
}
fn relates_through_input(
    relationship: &Relationship,
    changeset: &Changeset,
    actor: &Value,
) -> bool {
    let Some([(inputs, opts)]) = changeset.relationships.get(&relationship.name).map(|m| &m[..])
    else {
        return false;
    };
    let [input] = &inputs[..] else { return false };
    let key = relationship.destination().primary_key();
    matches!(opts.on_lookup, OnLookup::Relate)
        && key.iter().all(|name| {
            let wanted = actor.field(*name);
            wanted.is_truthy() && input.get_field(*name).is_some_and(|v| v.loose_eq(&wanted))
        })
}

// ------------------------------------------------------------------------------------- Filters

/// Passes for the records that match the expression.
pub fn expression(expr: impl Into<Expr>) -> CheckRef {
    filter_check(ExpressionCheck { expr: expr.into() })
}
impl From<Expr> for CheckRef {
    fn from(expr: Expr) -> Self {
        expression(expr)
    }
}
/// `authorize_if true`: an expression that always has the same result.
impl From<bool> for CheckRef {
    fn from(result: bool) -> Self {
        expression(Expr::from(result))
    }
}
pub struct ExpressionCheck {
    pub expr: Expr,
}
impl FilterCheck for ExpressionCheck {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.Expression")
    }
    fn opts(&self) -> Keyword {
        kw! { expr: Value::expr(self.expr.clone()) }
    }
    fn describe(&self) -> Option<String> {
        Some(format!("{:?}", self.expr))
    }
    fn filter(&self, _actor: &Value, _state: &PolicyState) -> Result<Expr> {
        Ok(self.expr.clone())
    }
    fn prefer_expanded_description(&self) -> bool {
        true
    }
}

fn relationship(resource: Resource, name: Atom, check: &str) -> Result<&'static Arc<Relationship>> {
    resource.relationship(name).ok_or_else(|| {
        AshError::framework(format!(
            "No such relationship `{name:?}` for `{resource:?}`, required in `{check}` check"
        ))
    })
}
fn join(path: &[Atom]) -> String {
    path.iter().map(Atom::as_str).collect::<Vec<_>>().join(".")
}

/// Passes for records that are related to the actor by the path of relationships.
///
/// With the option `field`, the records are related to that relationship of the actor instead, for
/// example `relates_to_actor_via(:roles, field: :role)`.
///
/// Updates and destroys check the original data. Creates are checked once the record exists.
pub fn relates_to_actor_via(relationship_path: Vec<Atom>, opts: Keyword) -> CheckRef {
    filter_check(RelatesToActorVia { relationship_path, field: opts.get_atom("field") })
}
pub struct RelatesToActorVia {
    pub relationship_path: Vec<Atom>,
    pub field: Option<Atom>,
}
impl RelatesToActorVia {
    /// The last relationship of the path, and whether the path can lead to many records.
    fn relationship(&self, mut resource: Resource) -> Result<(&'static Relationship, bool)> {
        let mut found: Option<(&Relationship, bool)> = None;
        for name in &self.relationship_path {
            let relationship = resource.relationship(*name).ok_or_else(|| {
                AshError::framework(format!(
                    "No such relationship ':{name}' for {resource:?}, required in \
                     `relates_to_actor` check"
                ))
            })?;
            resource = relationship.destination();
            let many = found.is_some_and(|(_, many)| many);
            found = Some((relationship, many || relationship.is_many()));
        }
        found.ok_or_else(|| {
            AshError::framework("`relates_to_actor_via` requires a non-empty relationship path")
        })
    }
    /// Where the actor holds the value of a primary key field.
    fn actor_path(&self, actor: &Value, key: Atom) -> Result<Vec<Value>> {
        let Some(field) = self.field else {
            require_loaded(actor, &[key], None)?;
            return Ok(vec![Value::Atom(key)]);
        };
        let through = || vec![Value::Atom(field), Value::Atom(key)];
        if actor.is_nil() {
            return Ok(through());
        }
        let relationship = actor.as_record().and_then(|record| record.resource.relationship(field));
        if let Some(relationship) = relationship
            && relationship.type_ == RelationshipType::BelongsTo
            && relationship.destination_attribute() == key
        {
            // The actor usually has the source attribute, without loading the relationship.
            let source = relationship.source_attribute();
            if !actor.field(source).is_not_loaded() {
                return Ok(vec![Value::Atom(source)]);
            }
            require_loaded(actor, &[field, key], Some(source))?;
            return Ok(through());
        }
        require_loaded(actor, &[field, key], None)?;
        Ok(through())
    }
    fn reference(&self, field: Atom) -> Expr {
        Expr::reference(Ref::new(RefField::Name(field), self.relationship_path.clone()))
    }
}
fn require_loaded(actor: &Value, path: &[Atom], better: Option<Atom>) -> Result<()> {
    let segments: Vec<Value> = path.iter().map(|name| Value::Atom(*name)).collect();
    if !actor.get_path(&segments).is_not_loaded() {
        return Ok(());
    }
    let hint = better
        .map(|field| {
            format!(
                "\n\nHint: Loading `{field:?}` is more optimal than loading the full relationship."
            )
        })
        .unwrap_or_default();
    Err(AshError::framework(format!(
        "Actor field is not loaded: {path:?}\n\nActor: {actor:?}\n\nEnsure the field is loaded on \
         the actor before using it in a `relates_to_actor_via` check.{hint}\n"
    )))
}
impl FilterCheck for RelatesToActorVia {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.RelatesToActorVia")
    }
    fn opts(&self) -> Keyword {
        kw! {
            relationship_path: Value::list(self.relationship_path.iter().copied()),
            field: self.field,
        }
    }
    fn describe(&self) -> Option<String> {
        Some(format!("record.{} == actor", join(&self.relationship_path)))
    }
    fn filter(&self, actor: &Value, state: &PolicyState) -> Result<Expr> {
        let (relationship, many) = self.relationship(state.resource)?;
        // Field policies become calculations, which can not refer to related records directly.
        let exists = many || state.for_fields.is_some();
        let mut filter = Expr::from(true);
        for key in relationship.destination().primary_key() {
            let actor = Expr::Template(Template::Actor(self.actor_path(actor, *key)?));
            let field = if exists { Expr::field(*key) } else { self.reference(*key) };
            filter = both(filter, field.eq(actor));
        }
        Ok(if exists { related_exists(&self.relationship_path, filter) } else { filter })
    }
    fn reject(&self, actor: &Value, state: &PolicyState) -> Result<Option<Expr>> {
        let (relationship, many) = self.relationship(state.resource)?;
        let rejected = self.filter(actor, state)?.not();
        if many || state.for_fields.is_some() {
            return Ok(Some(rejected));
        }
        let key = relationship.destination().primary_key().iter();
        let missing = key
            .map(|name| Expr::call("is_nil", vec![self.reference(*name)]))
            .fold(Expr::from(true), both);
        Ok(Some(rejected.or(missing)))
    }
}
fn related_exists(path: &[Atom], expr: Expr) -> Expr {
    let path: Vec<&str> = path.iter().map(Atom::as_str).collect();
    Expr::exists(&path, expr)
}

/// Passes when the actor could read a related record: when it exists, and the policies of its read
/// action allow it.
///
/// The option `action` names the read action, by default the `read_action` of the relationship, or
/// the primary one. It is used without arguments, and its policies must not need runtime checks.
///
/// When records are loaded through the relationship, the related record was authorized before. An
/// [`accessing_from`] check above this one avoids doing it again.
pub fn can_read(relationship_path: Vec<Atom>, opts: Keyword) -> CheckRef {
    filter_check(CanRead { relationship_path, action: opts.get_atom("action") })
}
pub struct CanRead {
    pub relationship_path: Vec<Atom>,
    pub action: Option<Atom>,
}
thread_local! {
    /// The actions that `can_read` is authorizing right now.
    static CAN_READ_STACK: RefCell<Vec<(Resource, Atom)>> = const { RefCell::new(vec![]) };
}
struct StackEntry;
impl StackEntry {
    fn push(key: (Resource, Atom), resource: Resource, path: &[Atom]) -> Result<StackEntry> {
        CAN_READ_STACK.with_borrow_mut(|stack| {
            if !stack.contains(&key) {
                stack.push(key);
                return Ok(StackEntry);
            }
            let (destination, action) = key;
            let stack: Value =
                stack.iter().chain([&key]).map(|(resource, name)| (*resource, *name)).collect();
            let message = format!(
                "Detected a cycle in `can_read` checks.\n\n\
                 Authorizing `{destination:?}.{action}` requires evaluating a `can_read`\n\
                 check on `{resource:?}` via `{}`, which in turn requires\n\
                 authorizing `{destination:?}.{action}` again.\n\nStack: {stack:?}\n",
                join(path)
            );
            Err(AshError::framework(message))
        })
    }
}
impl Drop for StackEntry {
    fn drop(&mut self) {
        CAN_READ_STACK.with_borrow_mut(|stack| {
            stack.pop();
        });
    }
}
impl CanRead {
    fn read_action(&self, relationship: &Relationship) -> Result<&'static Arc<Action>> {
        let destination = relationship.destination();
        if let Some(name) = self.action {
            return destination.action_of_type(name, ActionType::Read).ok_or_else(|| {
                AshError::framework(format!(
                    "No such read action `{name:?}` on `{destination:?}`, required in `can_read` \
                     check"
                ))
            });
        }
        relationship
            .read_action
            .and_then(|name| destination.action(name))
            .or_else(|| destination.primary_action(ActionType::Read))
            .ok_or_else(|| {
                AshError::framework(format!(
                    "No read action specified for `can_read` check on relationship `{0}`,\nand \
                     `{destination:?}` has no primary read action.\n\nSpecify one with \
                     `can_read({0:?}, action: :action_name)`\n",
                    relationship.name
                ))
            })
    }
}
impl FilterCheck for CanRead {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Check.CanRead")
    }
    fn opts(&self) -> Keyword {
        kw! {
            relationship_path: Value::list(self.relationship_path.iter().copied()),
            action: self.action,
        }
    }
    fn describe(&self) -> Option<String> {
        let path = join(&self.relationship_path);
        Some(match self.action {
            Some(action) => format!("actor can read record.{path} via {action:?}"),
            None => format!("actor can read record.{path}"),
        })
    }
    fn filter(&self, actor: &Value, state: &PolicyState) -> Result<Expr> {
        let mut resource = state.resource;
        let mut last = None;
        for name in &self.relationship_path {
            let found = relationship(resource, *name, "can_read")?;
            resource = found.destination();
            last = Some(found);
        }
        let last = last.ok_or_else(|| {
            AshError::framework("`can_read` requires a non-empty relationship path")
        })?;
        let action = self.read_action(last)?;
        let domain = resource.domain().or(state.domain);
        let tenant = state.subject().and_then(|s| s.as_ref().tenant().cloned());

        let key = (resource, action.name);
        let _entry = StackEntry::push(key, state.resource, &self.relationship_path)?;
        let query = readable_query(resource, action.name, actor, tenant, domain)?;
        let filter = authorized_filter(query, actor)?;
        Ok(if filter.is_false() { filter } else { related_exists(&self.relationship_path, filter) })
    }
}
fn readable_query(
    resource: Resource,
    action: Atom,
    actor: &Value,
    tenant: Option<Value>,
    domain: Option<Domain>,
) -> Result<Query> {
    let opts = Opts { actor: Some(actor.clone()), tenant, domain, ..Opts::default() };
    let query = Query::new(resource).for_read(action, Map::new(), opts);
    match query.to_error() {
        None => Ok(query),
        Some(error) => Err(AshError::framework(format!(
            "Could not build a query for `{resource:?}.{action}` in a `can_read` check.\n\n\
             `can_read` builds the related read action's query with no arguments, so read actions\n\
             with required arguments cannot be used.\n\nErrors:\n\n{error}\n"
        ))),
    }
}
/// The filter of the action, with the filter that authorizes it, like when the query is run.
fn authorized_filter(query: Query, actor: &Value) -> Result<Expr> {
    let (resource, action) = (query.resource, query.action.as_ref().map(|a| a.name));
    let opts = Opts {
        alter_source: Some(true),
        run_queries: Some(false),
        no_check: Some(true),
        pre_flight: Some(false),
        maybe_is: Some(Value::Bool(false)),
        ..Opts::default()
    };
    let query = Checkable::from(query);
    let domain = query.domain(&opts)?;
    match crate::can::authorize_subject(query, domain, actor.clone(), opts) {
        Ok(Authorization::Yes(Altered { subject: Some(Subject::Query(query)), .. })) => {
            Ok(query.filter.and_then(|f| f.expression).unwrap_or_else(|| true.into()))
        }
        Ok(Authorization::Yes(_)) => Ok(true.into()),
        Ok(Authorization::No(_) | Authorization::Maybe) => Ok(false.into()),
        Err(error) if must_pass_strict_check(&error) => Err(AshError::framework(format!(
            "Cannot use `can_read` for `{resource:?}.{}`.\n\n\
             The policies for that action require runtime checks, which cannot be expressed as a\n\
             filter. `can_read` can only be used when the related resource's read action can be \
             fully\nauthorized with filter checks (`expr/1`, `relates_to_actor_via/2`, etc.) and \
             simple\nchecks (`actor_attribute_equals/2`, `actor_present/0`, etc.).\n",
            action.map(|a| a.to_string()).unwrap_or_default()
        ))),
        Err(error) => Err(error),
    }
}
fn must_pass_strict_check(error: &AshError) -> bool {
    error.leaves().iter().any(|error| {
        error.kind() == ErrorKind::MustPassStrictCheck
            || error.kind() == ErrorKind::Policy
                && error.get("must_pass_strict_check?") == Some(&Value::Bool(true))
    })
}
