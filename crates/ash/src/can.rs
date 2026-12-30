//! Checking whether an action is allowed, without running it (`Ash.Can`), and the authorization of
//! actions that do run.
//!
//! Everything goes through [`authorize`]. The functions below it are shorthands with the options
//! that each kind of action uses.

pub(crate) mod recheck;

use crate::actions::helpers::{authorization_span, data_layer_result, maybe_embedded_domain};
use crate::actions::read::scope::{CalcScope, add_calc_context_to_query, parent_stack};
use crate::actions::read::{counts_all, run_authorize_results};
use crate::authorizer::{
    Authorizer, AuthorizerContext, AuthorizerState, CheckResult, FieldAccess, ForbiddenReason,
    StrictCheckResult,
};
use crate::changeset::{BeforeAction, ChangesetData, Initial};
use crate::config::LogLevel;
use crate::data_layer::{self, Feature};
use crate::error::{to_error_class, without_input_kind};
use crate::expr::{TemplateOpts, fill_template};
use crate::filter::{Filter, HydrateContext, hydrate_refs};
use crate::resource::{ActionType, AuthorizeWith};
use crate::{
    ActionInput, AshError, Atom, Changeset, Domain, ErrorClass, ErrorKind, Expr, Map, Opts, Query,
    Record, Resource, ResourceModule, Result, Subject, Value, atom,
};
use std::sync::Arc;

// ------------------------------------------------------------------------------------- Subjects

/// Something that can be checked: a subject, or a resource, record or subject with an action.
#[derive(Clone, Debug)]
pub enum Checkable {
    Subject(Box<Subject>),
    Action {
        resource: Resource,
        action: Atom,
        input: Map,
    },
    Record {
        record: Box<Record>,
        action: Atom,
        input: Map,
    },
    /// A subject that the action still has to be applied to.
    SubjectAction {
        subject: Box<Subject>,
        action: Atom,
        input: Map,
    },
}
impl Checkable {
    pub fn resource(&self) -> Resource {
        match self {
            Checkable::Subject(subject) | Checkable::SubjectAction { subject, .. } => {
                (**subject).as_ref().resource()
            }
            Checkable::Action { resource, .. } => *resource,
            Checkable::Record { record, .. } => record.resource,
        }
    }
    /// The domain of the subject or resource, or the one in the options (`Ash.Helpers.domain!/2`).
    pub fn domain(&self, opts: &Opts) -> Result<Domain> {
        let own = match self {
            Checkable::Subject(subject) | Checkable::SubjectAction { subject, .. } => {
                (**subject).as_ref().domain()
            }
            _ => None,
        };
        let resource = self.resource();
        own.or_else(|| resource.domain())
            .or_else(|| maybe_embedded_domain(resource))
            .or(opts.domain)
            .ok_or_else(|| {
                AshError::framework(format!(
                    "Could not determine domain for {resource:?}. Please specify the `:domain` option."
                ))
            })
    }
    /// The same check with other input.
    pub fn with_input(mut self, new: impl Into<Map>) -> Self {
        match &mut self {
            Checkable::Subject(_) => {}
            Checkable::Action { input, .. }
            | Checkable::Record { input, .. }
            | Checkable::SubjectAction { input, .. } => *input = new.into(),
        }
        self
    }
}
impl From<Query> for Checkable {
    fn from(value: Query) -> Self {
        Checkable::Subject(Box::new(value.into()))
    }
}
impl From<Changeset> for Checkable {
    fn from(value: Changeset) -> Self {
        Checkable::Subject(Box::new(value.into()))
    }
}
impl From<ActionInput> for Checkable {
    fn from(value: ActionInput) -> Self {
        Checkable::Subject(Box::new(value.into()))
    }
}
impl From<Subject> for Checkable {
    fn from(value: Subject) -> Self {
        Checkable::Subject(Box::new(value))
    }
}
/// What an action can be checked on.
trait ActionTarget {
    fn checkable(self, action: Atom, input: Map) -> Checkable;
}
impl ActionTarget for Resource {
    fn checkable(self, action: Atom, input: Map) -> Checkable {
        Checkable::Action { resource: self, action, input }
    }
}
impl ActionTarget for Record {
    fn checkable(self, action: Atom, input: Map) -> Checkable {
        Checkable::Record { record: Box::new(self), action, input }
    }
}
impl ActionTarget for &Record {
    fn checkable(self, action: Atom, input: Map) -> Checkable {
        self.clone().checkable(action, input)
    }
}
macro_rules! subject_target {
    ($($t:ty),*) => {$(
        impl ActionTarget for $t {
            fn checkable(self, action: Atom, input: Map) -> Checkable {
                Checkable::SubjectAction { subject: Box::new(self.into()), action, input }
            }
        }
    )*};
}
subject_target!(Query, Changeset, ActionInput);
macro_rules! checkable_from {
    ($($t:ty),*) => {$(
        impl From<($t, &str)> for Checkable {
            fn from((target, action): ($t, &str)) -> Self {
                target.checkable(Atom::new(action), Map::new())
            }
        }
        impl From<($t, &str, Map)> for Checkable {
            fn from((target, action, input): ($t, &str, Map)) -> Self {
                target.checkable(Atom::new(action), input)
            }
        }
    )*};
}
checkable_from!(Resource, Record, &Record, Query, Changeset, ActionInput);
/// Lets the marker types of `resource!` be used.
impl<T: ResourceModule> From<(T, &str)> for Checkable {
    fn from((_, action): (T, &str)) -> Self {
        Checkable::from((T::resource(), action))
    }
}
impl<T: ResourceModule> From<(T, &str, Map)> for Checkable {
    fn from((_, action, input): (T, &str, Map)) -> Self {
        Checkable::from((T::resource(), action, input))
    }
}

/// One of several checks, with options that only apply to it.
#[derive(Clone, Debug)]
pub struct CanCheck {
    pub subject: Checkable,
    pub opts: Opts,
}
impl<T: Into<Checkable>> From<T> for CanCheck {
    fn from(subject: T) -> Self {
        CanCheck { subject: subject.into(), opts: Opts::default() }
    }
}
impl CanCheck {
    pub fn with_opts(subject: impl Into<Checkable>, opts: impl Into<Opts>) -> Self {
        CanCheck { subject: subject.into(), opts: opts.into() }
    }
}

/// What the visibility of fields is evaluated for: a resource, with its primary read action, or
/// anything that can be checked.
#[derive(Clone, Debug)]
pub enum FieldsSubject {
    Resource(Resource),
    Checkable(Checkable),
}
impl From<Resource> for FieldsSubject {
    fn from(value: Resource) -> Self {
        FieldsSubject::Resource(value)
    }
}
impl<T: ResourceModule> From<T> for FieldsSubject {
    fn from(_: T) -> Self {
        FieldsSubject::Resource(T::resource())
    }
}
macro_rules! fields_subject_from {
    ($($t:ty),*) => {$(
        impl From<$t> for FieldsSubject {
            fn from(value: $t) -> Self {
                FieldsSubject::Checkable(value.into())
            }
        }
    )*};
}
fields_subject_from!(Checkable, Query, Changeset, ActionInput, Subject);
impl<'a, T> From<(T, &'a str)> for FieldsSubject
where
    Checkable: From<(T, &'a str)>,
{
    fn from(value: (T, &'a str)) -> Self {
        FieldsSubject::Checkable(value.into())
    }
}

// ------------------------------------------------------------------------------------ Questions

/// The detailed answer of a check.
#[derive(Clone, Debug)]
pub enum CanOutcome {
    /// Allowed. With `alter_source`, the subject with everything applied that authorization needs:
    /// run it instead of the original.
    Yes(Option<Box<Subject>>),
    /// Not allowed. The error is present when `return_forbidden_error` is set.
    No(Option<AshError>),
    /// It depends on data.
    Maybe,
}
impl CanOutcome {
    /// The answer, or `None` when it depends on data.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            CanOutcome::Yes(_) => Some(true),
            CanOutcome::No(_) => Some(false),
            CanOutcome::Maybe => None,
        }
    }
}

/// `Ash.can?/3`
pub fn can(subject: Checkable, actor: Value, mut opts: Opts) -> Result<bool> {
    opts.maybe_is.get_or_insert(Value::Bool(true));
    let maybe_is = opts.maybe_is.as_ref().is_some_and(Value::is_truthy);
    let return_error = Opts::is_true(opts.return_forbidden_error);
    match can_outcome(subject, actor, opts)? {
        CanOutcome::Yes(_) => Ok(true),
        CanOutcome::No(Some(error)) if return_error => Err(error),
        CanOutcome::No(_) => Ok(false),
        CanOutcome::Maybe => Ok(maybe_is),
    }
}
/// `Ash.can/3`
pub fn can_outcome(subject: Checkable, actor: Value, opts: Opts) -> Result<CanOutcome> {
    let domain = subject.domain(&opts)?;
    match authorize(subject, domain, actor, opts).map_err(to_error_class)? {
        Authorization::Yes(altered) => Ok(CanOutcome::Yes(altered.subject.map(Box::new))),
        Authorization::No(error) => Ok(CanOutcome::No(error)),
        Authorization::Maybe => Ok(CanOutcome::Maybe),
    }
}
/// `Ash.can_do_all?/3`: whether every check passes. Stops at the first one that does not.
pub fn can_do_all(checks: Vec<CanCheck>, actor: Value, mut opts: Opts) -> Result<bool> {
    opts.maybe_is.get_or_insert(Value::Bool(true));
    opts.short_circuit.get_or_insert(true);
    let maybe_is = opts.maybe_is.as_ref().is_some_and(Value::is_truthy);
    let outcomes = can_do_each(checks, actor, opts)?;
    Ok(outcomes.into_iter().all(|outcome| outcome.unwrap_or(maybe_is)))
}
/// `Ash.can_do_all/3`: the answers in the order of the checks, `None` when it depends on data.
/// With `short_circuit`, nothing is checked after the first `false`. Options of a check win over
/// the shared ones.
pub fn can_do_each(checks: Vec<CanCheck>, actor: Value, opts: Opts) -> Result<Vec<Option<bool>>> {
    let short_circuit = Opts::is_true(opts.short_circuit);
    let (actor, shared) = resolve_scope(actor, opts);
    let mut outcomes = Vec::with_capacity(checks.len());
    for check in checks {
        let opts = check.opts.or(shared.clone());
        let return_error = Opts::is_true(opts.return_forbidden_error);
        let outcome = can_outcome(check.subject, actor.clone(), opts)?;
        if return_error && let CanOutcome::No(Some(error)) = outcome {
            return Err(to_error_class(error));
        }
        outcomes.push(outcome.as_bool());
        if short_circuit && outcomes.last() == Some(&Some(false)) {
            break;
        }
    }
    Ok(outcomes)
}

/// Applies the scope. A `nil` actor together with a scope stands for the actor of the scope.
pub(crate) fn resolve_scope(actor: Value, opts: Opts) -> (Value, Opts) {
    let is_from_scope = opts.scope.is_some() && actor.is_nil();
    let opts = opts.apply_scope();
    match &opts.actor {
        Some(scoped) if is_from_scope => (scoped.clone(), opts),
        _ => (actor, opts),
    }
}

/// `Ash.can_see_fields/4`: which of the fields the actor can see. Fields whose visibility depends
/// on the record are visible, unless `filter_is` says otherwise, or a record is given as `data`.
pub fn visible_fields(
    subject: FieldsSubject,
    fields: &[Atom],
    actor: Value,
    opts: Opts,
) -> Result<Vec<(Atom, bool)>> {
    let filter_is = opts.filter_is.unwrap_or(true);
    let results = evaluate_field_policies(subject, fields, actor, opts).map_err(to_error_class)?;
    Ok(results
        .into_iter()
        .map(|(field, access)| match access {
            FieldAccess::Allowed(visible) => (field, visible),
            FieldAccess::Filter(_) => (field, filter_is),
        })
        .collect())
}

/// Evaluates the field policies of fields for an action, without needing any records.
///
/// When a record is given as `data`, or by the subject, fields whose visibility depends on the
/// record are decided for it. With `run_queries: false` only the values that are loaded on the
/// record are used for that, and what can not be decided remains a filter.
pub fn evaluate_field_policies(
    subject: FieldsSubject,
    fields: &[Atom],
    actor: Value,
    opts: Opts,
) -> Result<Vec<(Atom, FieldAccess)>> {
    let subject = match subject {
        FieldsSubject::Checkable(subject) => subject,
        FieldsSubject::Resource(resource) => {
            let action = resource.require_primary_action(ActionType::Read)?;
            Checkable::Action { resource, action: action.name, input: Map::new() }
        }
    };
    let domain = subject.domain(&opts)?;
    let (actor, mut opts) = resolve_scope(actor, opts);
    let resource = subject.resource();
    validate_fields(resource, fields)?;
    let mut subject = build_subject(subject, domain, &actor, &mut opts)?;
    if subject.as_ref().action().is_none() {
        return Err(AshError::framework(
            "Cannot evaluate field policies for a subject without an action.\n\n\
             Use `for_read/3` (or the equivalent for your subject) to set an action first.\n",
        ));
    }
    set_domain(&mut subject, domain);
    check_domain(domain, resource)?;
    let results =
        crate::authorizer::evaluate_field_policies(&subject, fields, &actor, Some(domain))?;
    match opts.data.take() {
        Some(data) => resolve_filters_with_data(results, resource, data, actor, domain, &opts),
        None => Ok(results),
    }
}

fn validate_fields(resource: Resource, fields: &[Atom]) -> Result<()> {
    let known = |field: &Atom| {
        resource.attribute(*field).is_some()
            || resource.calculation(*field).is_some()
            || resource.aggregate(*field).is_some()
    };
    let invalid: Vec<Value> =
        fields.iter().filter(|f| !known(f)).map(|f| Value::Atom(*f)).collect();
    if invalid.is_empty() {
        return Ok(());
    }
    Err(AshError::framework(format!(
        "Invalid field(s) provided when evaluating field policies: {:?}\n\n\
         Only attributes, calculations and aggregates on {resource:?} are supported.\n\
         Field policies do not apply to relationships.\n",
        Value::list(invalid),
    )))
}

fn resolve_filters_with_data(
    mut results: Vec<(Atom, FieldAccess)>,
    resource: Resource,
    data: Vec<Record>,
    actor: Value,
    domain: Domain,
    opts: &Opts,
) -> Result<Vec<(Atom, FieldAccess)>> {
    if let Some(invalid) = data.iter().find(|r| r.resource != resource) {
        return Err(AshError::framework(format!(
            "Invalid record provided in the `data` option when evaluating field policies: \
             {invalid:?}\n\nExpected a record of {resource:?}.\n"
        )));
    }
    // Fields of the same field policies share their filter, which is only evaluated once.
    let mut filters: Vec<Expr> = vec![];
    for (_, access) in &results {
        if let FieldAccess::Filter(filter) = access
            && !filters.contains(filter)
        {
            filters.push(filter.clone());
        }
    }
    if filters.is_empty() {
        return Ok(results);
    }
    let decisions = if opts.run_queries.unwrap_or(true) {
        crate::policy::authorizer::evaluate_on_records(
            data,
            &filters,
            &Opts {
                actor: Some(actor),
                tenant: opts.tenant.clone(),
                domain: Some(domain),
                ..Opts::default()
            },
        )?
        .1
        .into_iter()
        .map(|visible| FieldAccess::Allowed(visible.into_iter().all(|v| v)))
        .collect()
    } else {
        filters
            .iter()
            .map(|filter| evaluate_in_memory(filter, &data, resource, &actor, opts))
            .collect::<Result<Vec<_>>>()?
    };
    for (_, access) in &mut results {
        if let FieldAccess::Filter(filter) = access
            && let Some(position) = filters.iter().position(|f| f == filter)
        {
            *access = decisions[position].clone();
        }
    }
    Ok(results)
}

/// Decides a filter with the loaded values of the records. It remains a filter when they are not
/// sufficient, but a record that certainly does not match decides it.
fn evaluate_in_memory(
    filter: &Expr,
    data: &[Record],
    resource: Resource,
    actor: &Value,
    opts: &Opts,
) -> Result<FieldAccess> {
    use crate::expr::function::Evaluated;
    let templates = TemplateOpts {
        actor: Some(actor),
        tenant: opts.tenant.as_ref(),
        ..TemplateOpts::default()
    };
    let filter = fill_template(filter, &templates)?;
    let mut result = FieldAccess::Allowed(true);
    for record in data {
        let eval_opts = crate::expr::EvalOpts {
            record: Some(record.clone()),
            resource: Some(resource),
            unknown_on_unknown_refs: true,
            ..Default::default()
        };
        match crate::expr::eval(&filter, &eval_opts) {
            Ok(Evaluated::Known(value)) if !value.is_truthy() => {
                return Ok(FieldAccess::Allowed(false));
            }
            Ok(Evaluated::Known(_)) => {}
            _ => result = FieldAccess::Filter(filter.clone()),
        }
    }
    Ok(result)
}

// --------------------------------------------------------------------------- Authorizing actions

/// Whether something is authorized: the altered subject to continue with, or the forbidden error.
#[derive(Clone, Debug)]
pub enum Authorized<T> {
    Yes(T),
    Forbidden(AshError),
}
impl<T> Authorized<T> {
    /// The subject, with a forbidden error as `Err`.
    pub fn into_result(self) -> Result<T> {
        match self {
            Authorized::Yes(value) => Ok(value),
            Authorized::Forbidden(error) => Err(error),
        }
    }
    fn map<U>(self, f: impl FnOnce(T) -> U) -> Authorized<U> {
        match self {
            Authorized::Yes(value) => Authorized::Yes(f(value)),
            Authorized::Forbidden(error) => Authorized::Forbidden(error),
        }
    }
}

/// The options every action uses to authorize itself.
pub(crate) fn action_opts(pre_flight: bool) -> Opts {
    Opts::new()
        .alter_source(true)
        .return_forbidden_error(true)
        .maybe_is(false)
        .pre_flight(pre_flight)
}
fn run(subject: Subject, actor: Option<&Value>, opts: Opts) -> Result<Authorized<Altered>> {
    let subject = Checkable::from(subject);
    let domain = subject.domain(&opts)?;
    match authorize_subject(subject, domain, actor.cloned().unwrap_or(Value::Nil), opts)? {
        Authorization::Yes(altered) => Ok(Authorized::Yes(altered)),
        Authorization::No(error) => Ok(Authorized::Forbidden(
            error.unwrap_or_else(|| crate::authorizer::forbidden_error(vec![])),
        )),
        Authorization::Maybe => {
            Ok(Authorized::Forbidden(crate::authorizer::forbidden_error(vec![])))
        }
    }
}

/// How [`authorize_read`] deals with what can not be decided up front.
#[derive(Clone, Default)]
pub struct ReadAuthorization {
    pub filter_with: Option<AuthorizeWith>,
    /// The records are never seen, so checks that need them forbid the read.
    pub no_check: bool,
    /// The changeset that will be applied to the records.
    pub atomic_changeset: Option<Box<Changeset>>,
}
/// Authorizes a query that is about to run. Run the returned query: its filter only matches records
/// that are allowed, its `authorize_results` hooks have to be applied to the records, and it loads
/// the calculations that decide which fields are visible. A query of a resource without authorizers
/// is returned as it is.
pub fn authorize_read(
    query: Query,
    actor: Option<&Value>,
    how: &ReadAuthorization,
) -> Result<Authorized<Query>> {
    if query.resource.authorizers().is_empty() {
        return Ok(Authorized::Yes(query));
    }
    let opts = Opts {
        run_queries: Some(false),
        filter_with: how.filter_with,
        no_check: Some(how.no_check),
        atomic_changeset: how.atomic_changeset.clone(),
        ..action_opts(false)
    };
    let original = query.clone();
    Ok(run(query.into(), actor, opts)?
        .map(|altered| altered.subject.and_then(Subject::into_query).unwrap_or(original)))
}
/// Authorizes a changeset that is about to run. Run the returned changeset: hooks were added to it
/// for checks that need the data.
pub(crate) fn authorize_write(
    changeset: Changeset,
    actor: Option<&Value>,
    opts: Opts,
) -> Result<Authorized<Changeset>> {
    if changeset.resource.authorizers().is_empty() {
        return Ok(Authorized::Yes(changeset));
    }
    let original = changeset.clone();
    Ok(run(changeset.into(), actor, opts)?
        .map(|altered| altered.subject.and_then(Subject::into_changeset).unwrap_or(original)))
}
/// Authorizes a changeset that is applied to all records of a query at once. Returns both with
/// everything applied. An `InitialDataRequired` error means that it has to be done record by
/// record.
pub fn authorize_atomic(
    query: Query,
    changeset: Changeset,
    actor: Option<&Value>,
    filter_with: Option<AuthorizeWith>,
) -> Result<Authorized<(Changeset, Query)>> {
    if changeset.resource.authorizers().is_empty() {
        return Ok(Authorized::Yes((changeset, query)));
    }
    let opts = Opts {
        run_queries: Some(false),
        no_check: Some(true),
        filter_with,
        atomic_changeset: Some(Box::new(changeset.clone())),
        base_query: Some(Box::new(query.clone())),
        on_must_pass_strict_check: Some(
            AshError::new(ErrorKind::InitialDataRequired).with("source", "must pass strict check"),
        ),
        ..action_opts(false)
    };
    let original = changeset.clone();
    Ok(run(changeset.into(), actor, opts)?.map(|altered| {
        (
            altered.subject.and_then(Subject::into_changeset).unwrap_or(original),
            altered.query.map_or(query, |query| *query),
        )
    }))
}
/// Authorizes a generic action.
pub fn authorize_action_input(input: &ActionInput, actor: Option<&Value>) -> Result<()> {
    if input.private.authorize == Some(false) {
        return Ok(());
    }
    let Some(action) = &input.action else { return Ok(()) };
    let nil = Value::Nil;
    let context = AuthorizerContext::new(input.clone());
    for authorizer in input.resource.authorizers() {
        let state =
            authorizer.initial_state(actor.unwrap_or(&nil), input.resource, action, input.domain);
        let filter = match authorizer.strict_check(state, &context) {
            StrictCheckResult::Authorized(_) => continue,
            StrictCheckResult::Error(error) => return Err(error),
            StrictCheckResult::Filter(filter, _)
            | StrictCheckResult::FilterAndContinue(filter, _)
            | StrictCheckResult::FilterAndCheck(filter, _) => filter,
            StrictCheckResult::Continue(_) => {
                return Err(AshError::framework(format!(
                    "Cannot use runtime checks with generic actions\n\n\
                     Must use only simple checks or other checks that can be resolved without \
                     returning results {:?}.{}\n",
                    input.resource, action.name
                )));
            }
        };
        return Err(AshError::framework(format!(
            "Cannot use filter checks with generic actions\n\n\
             Received {filter:?} when authorizing {:?}.{}\n",
            input.resource, action.name
        )));
    }
    Ok(())
}

/// Adds the calculations to a query that decide which fields of the records are visible. For reads
/// whose records are not authorized themselves, such as loads on existing records.
pub fn add_field_level_auth(query: Query, actor: Option<&Value>) -> Query {
    let Some(action) = query.action.clone() else { return query };
    let resource = query.resource;
    let nil = Value::Nil;
    resource.authorizers().iter().fold(query, |query, authorizer| {
        let state =
            authorizer.initial_state(actor.unwrap_or(&nil), resource, &action, query.domain);
        let context = AuthorizerContext::new(query.clone());
        match authorizer.add_calculations(query.clone().into(), state, &context) {
            Ok((subject, _)) => subject.into_query().unwrap_or(query),
            Err(error) => query.add_error(error),
        }
    })
}

/// Turns the placeholder that [`AuthorizeWith::Error`] puts into a query into the error of the
/// authorizer that did it. Other errors are returned as they are.
pub fn replace_placeholder(error: AshError, query: &Query) -> AshError {
    let Some(placeholder) = error.find(ErrorKind::Placeholder) else { return error };
    let name = placeholder.get("authorizer").and_then(Value::as_text).unwrap_or_default();
    let states = &query.private.authorizer_states;
    let state = states.iter().find(|(authorizer, _)| authorizer.as_str() == name);
    let authorizer =
        query.resource.authorizers().iter().find(|authorizer| authorizer.name() == name);
    match (authorizer, state) {
        (Some(authorizer), Some((_, state))) => {
            authorizer.exception(ForbiddenReason::Forbidden, state)
        }
        _ => error,
    }
}

// ----------------------------------------------------------------------------------- The engine

/// The outcome of [`authorize`].
#[derive(Clone, Debug)]
pub enum Authorization {
    Yes(Altered),
    /// The error is present when `return_forbidden_error` is set, or when the subject is invalid.
    No(Option<AshError>),
    Maybe,
}
/// What to continue with after a request was authorized, when `alter_source` is set.
#[derive(Clone, Debug, Default)]
pub struct Altered {
    pub subject: Option<Subject>,
    /// The `base_query` with the authorization of a changeset applied to it.
    pub query: Option<Box<Query>>,
}

/// An authorizer that did not decline, with what is needed to ask it again.
#[derive(Clone)]
struct Consulted {
    authorizer: &'static dyn Authorizer,
    state: AuthorizerState,
    context: AuthorizerContext,
}
impl Consulted {
    fn exception(&self, reason: ForbiddenReason) -> AshError {
        self.authorizer.exception(reason, &self.state)
    }
}
fn forbidden(consulted: &[Consulted]) -> AshError {
    match consulted {
        [consulted] => consulted.exception(ForbiddenReason::Forbidden),
        many => to_error_class(
            many.iter().map(|c| c.exception(ForbiddenReason::Forbidden)).collect::<Vec<_>>(),
        ),
    }
}

/// Whether an authorizer still has to look at the records.
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    Nothing,
    /// In the transaction of the action that writes the records, or after they were read.
    Check,
    /// At any time.
    CheckAnytime,
}

/// Filters for the records that an authorizer has checked.
struct CheckedRecords {
    allowed: Expr,
    denied: Expr,
}

/// What remains to be checked on a record after it was created.
#[derive(Clone)]
struct PendingCreate {
    consulted: Consulted,
    filter: Option<Expr>,
    /// Whether the authorizer has to check the record as well.
    check: bool,
}

/// The outcome of asking all authorizers.
enum Checked {
    Yes,
    /// Allowed for the records of the query.
    Query(Box<Query>),
    /// Allowed, if these checks succeed once the record is there.
    AfterCreate(Vec<PendingCreate>),
    /// Allowed, if the query finds the record in the transaction of the action.
    InTransaction(Box<Query>, Vec<Consulted>),
    /// Allowed, if the query still finds the record when it is written.
    UntilWritten(Box<Query>, Vec<Consulted>),
    No(Option<AshError>),
    Maybe,
}

struct Request<'a> {
    subject: Arc<Subject>,
    domain: Domain,
    actor: &'a Value,
    opts: &'a Opts,
}

/// Decides whether an actor may run an action. The implementation behind all other functions here;
/// see [`Opts`] for what the options do.
pub fn authorize(
    subject: Checkable,
    domain: Domain,
    actor: Value,
    opts: Opts,
) -> Result<Authorization> {
    let (actor, opts) = resolve_scope(actor, opts);
    let mut authorization = authorize_subject(subject, domain, actor.clone(), opts)?;
    if let Authorization::Yes(altered) = &mut authorization
        && let Some(Subject::Query(query)) = &mut altered.subject
    {
        // The caller runs the query without authorization.
        query.private.read.hides_dependencies_from = Some(actor);
    }
    Ok(authorization)
}
pub(crate) fn authorize_subject(
    subject: Checkable,
    domain: Domain,
    actor: Value,
    opts: Opts,
) -> Result<Authorization> {
    let (actor, mut opts) = resolve_scope(actor, opts);
    let pre_flight = opts.pre_flight.unwrap_or(true);
    let resource = subject.resource();
    check_actor_as_of(&actor, &opts)?;
    let mut subject = build_subject(subject, domain, &actor, &mut opts)?;
    if Opts::is_true(opts.validate) && !subject.as_ref().valid() {
        let errors = subject.as_ref().errors().to_vec();
        return Ok(Authorization::No(Some(to_error_class(errors))));
    }
    set_domain(&mut subject, domain);
    if pre_flight && !Opts::is_true(opts.reuse_values) {
        // Loaded calculations and relationships may be outdated.
        if let Some(data) = &mut opts.data {
            data.iter_mut().for_each(only_attributes);
        }
        if let Subject::Changeset(changeset) = &mut subject
            && let ChangesetData::Record(record) = &mut changeset.data
        {
            only_attributes(record);
        }
    }
    let private = private_mut(&mut subject);
    private.authorizer_log = Opts::is_true(opts.log);
    private.log_policy_breakdown = opts.log_policy_breakdown;
    check_domain(domain, resource)?;

    let request = Request { subject: Arc::new(subject), domain, actor: &actor, opts: &opts };
    span(&request.subject, "run_checks", &opts, || {
        let checked = request.check()?;
        request.finish(checked)
    })
}

impl Request<'_> {
    fn resource(&self) -> Resource {
        self.subject.as_ref().as_ref().resource()
    }
    fn action_name(&self) -> Atom {
        self.subject.as_ref().as_ref().action().map_or(atom!("nil"), |a| a.name)
    }
    fn is_create(&self) -> bool {
        matches!(&*self.subject, Subject::Changeset(c) if c.action_type == ActionType::Create)
    }
    fn initial_state(&self, authorizer: &'static dyn Authorizer) -> Result<AuthorizerState> {
        let subject = self.subject.as_ref().as_ref();
        let action = subject.action().ok_or_else(|| match subject.errors() {
            [] => AshError::framework("Cannot authorize a query or changeset without an action"),
            errors => to_error_class(errors.to_vec()),
        })?;
        Ok(authorizer.initial_state(self.actor, subject.resource(), action, Some(self.domain)))
    }
    fn context(&self) -> AuthorizerContext {
        AuthorizerContext {
            subject: Some(self.subject.clone()),
            changeset: None,
            domain: Some(self.domain),
            data: None,
        }
    }
    fn no(&self, error: impl FnOnce() -> AshError) -> Checked {
        Checked::No(Opts::is_true(self.opts.return_forbidden_error).then(error))
    }

    /// Asks every authorizer.
    fn check(&self) -> Result<Checked> {
        let opts = self.opts;
        let resource = self.resource();
        if resource.authorizers().is_empty() {
            if Opts::is_true(opts.log) {
                let message = format!("No authorizers present on {resource:?}");
                crate::config::log(LogLevel::Info, &message);
            }
            return Ok(Checked::Yes);
        }
        let alter_source = Opts::is_true(opts.alter_source);
        let base_query = opts.base_query.as_deref();
        let is_query = matches!(&*self.subject, Subject::Query(_));
        let mut query: Option<Query> = match &*self.subject {
            Subject::Query(query) => Some(base_query.unwrap_or(query).clone()),
            _ => base_query.cloned(),
        };
        let mut pending: Vec<PendingCreate> = vec![];
        // The one that was asked last comes first.
        let mut consulted: Vec<Consulted> = vec![];
        let mut needs_transaction = query.as_ref().is_some_and(|q| !q.authorize_results.is_empty());

        for &authorizer in resource.authorizers() {
            let context = self.context();
            let state = self.initial_state(authorizer)?;
            let (filter, check, state) = match authorizer.strict_check(state, &context) {
                StrictCheckResult::Error(error) if error.class() == ErrorClass::Forbidden => {
                    return Ok(self.no(|| error));
                }
                StrictCheckResult::Error(error) => return Err(without_input_kind(error)),
                StrictCheckResult::Authorized(state) => (None, Pending::Nothing, state),
                StrictCheckResult::Filter(filter, state) => (Some(filter), Pending::Nothing, state),
                StrictCheckResult::Continue(state) => (None, Pending::Check, state),
                StrictCheckResult::FilterAndContinue(filter, state) => {
                    (Some(filter), Pending::Check, state)
                }
                StrictCheckResult::FilterAndCheck(filter, state) => {
                    (Some(filter), Pending::CheckAnytime, state)
                }
            };
            let current = Consulted { authorizer, state, context };
            if filter.is_none() && check == Pending::Nothing {
                consulted.insert(0, current);
                continue;
            }
            if matches!(&*self.subject, Subject::ActionInput(_)) {
                return Err(AshError::framework(format!(
                    "Cannot use filter or runtime checks with generic actions\n\n\
                     Failed when authorizing {resource:?}.{}\n",
                    self.action_name()
                )));
            }
            let filter = filter.map(|filter| self.prepare_filter(&filter)).transpose()?;
            if self.is_create() {
                let filter = match filter {
                    Some(filter) => Filter::parse(resource, filter)?.expression,
                    None => None,
                };
                consulted.insert(0, current.clone());
                let check = check != Pending::Nothing;
                pending.insert(0, PendingCreate { consulted: current, filter, check });
                continue;
            }
            if check == Pending::Check && Opts::is_true(opts.no_check) {
                return Err(opts
                    .on_must_pass_strict_check
                    .clone()
                    .unwrap_or_else(|| current.exception(ForbiddenReason::MustPassStrictCheck)));
            }
            let can_check = opts.data.is_some() && opts.run_queries.unwrap_or(true);
            if check == Pending::Check && !alter_source && is_query && !can_check {
                // Nobody will run the checks on the records.
                return Ok(if opts.maybe_is == Some(Value::Bool(false)) {
                    self.no(|| current.exception(ForbiddenReason::Forbidden))
                } else {
                    self.maybe()
                });
            }
            let mut altered = query.take().unwrap_or_else(|| self.new_query());
            let check_now = check == Pending::CheckAnytime
                && (Opts::is_true(opts.no_check) || alter_source && counts_all(&altered));
            if let Some(filter) = filter {
                altered = if check_now {
                    let checked = self.check_now(&altered, filter.clone(), &current)?;
                    let filter = filter.and(checked.denied.not());
                    self.apply_filter(altered, filter, checked.allowed, &current)?
                } else {
                    self.apply_filter(altered, filter, true.into(), &current)?
                };
            }
            if check != Pending::Nothing && !check_now {
                add_runtime_check(&mut altered, current.clone(), opts);
            }
            needs_transaction |= check == Pending::Check;
            query = Some(altered);
            consulted.insert(0, current);
        }

        let run_queries = opts.run_queries.unwrap_or(true);
        if !pending.is_empty() {
            let known = run_queries || alter_source;
            return Ok(if known { Checked::AfterCreate(pending) } else { Checked::Maybe });
        }
        let Some(query) = query else { return Ok(Checked::Yes) };
        if run_queries {
            self.run_queries(query, consulted, needs_transaction)
        } else if alter_source {
            Ok(Checked::Query(Box::new(query)))
        } else {
            Ok(Checked::Maybe)
        }
    }

    fn maybe(&self) -> Checked {
        match &self.opts.maybe_is {
            Some(Value::Bool(true)) => Checked::Yes,
            Some(Value::Bool(false)) => Checked::No(None),
            _ => Checked::Maybe,
        }
    }

    /// Resolves the names in a filter, and the templates that refer to the changeset of an atomic
    /// write.
    fn prepare_filter(&self, filter: &Expr) -> Result<Expr> {
        let resource = self.resource();
        let mut filter = hydrate_refs(filter, &HydrateContext::new(resource))?;
        if let Some(changeset) = self.opts.atomic_changeset.as_deref() {
            filter = fill_from_changeset(&filter, self.actor, changeset)?;
        }
        // Nothing matches a filter that is `nil`, while no filter would match everything.
        Ok(if filter.is_nil() { false.into() } else { filter })
    }

    /// The query that the filters of authorizers are added to, when the subject is not a query.
    fn new_query(&self) -> Query {
        let subject = self.subject.as_ref().as_ref();
        let mut query = Query::new(self.resource())
            .set_domain(self.domain)
            .set_context(subject.context().clone());
        *query.private = subject.private().clone();
        query
    }

    /// Restricts a query to what the filter of an authorizer allows. What it does not match may be an
    /// error. `known` are the records that were there when they were checked, others are ignored.
    fn apply_filter(
        &self,
        query: Query,
        filter: Expr,
        known: Expr,
        current: &Consulted,
    ) -> Result<Query> {
        let Some(filter) = Filter::parse(self.resource(), filter)?.expression else {
            return Ok(query.filter(known));
        };
        if self.opts.filter_with != Some(AuthorizeWith::Error) {
            return Ok(query.filter(filter).filter(known));
        }
        let name = current.authorizer.name();
        let error = Expr::call(
            "error",
            vec![
                Expr::value(Atom::new(ErrorKind::Placeholder.name())),
                Expr::value(Map::new().with("authorizer", name.as_str())),
            ],
        );
        let mut query = query.filter(Expr::call("if", vec![filter, known, error]));
        let states = &mut query.private.authorizer_states;
        states.retain(|(authorizer, _)| *authorizer != name);
        states.push((name, current.state.clone()));
        Ok(query)
    }

    /// Checks the records of a query right away, for when nobody can do that once the query has run.
    /// `filter` is the one of the authorizer.
    fn check_now(
        &self,
        query: &Query,
        filter: Expr,
        current: &Consulted,
    ) -> Result<CheckedRecords> {
        let mut candidates = self.new_query();
        candidates.tenant = query.tenant.clone();
        candidates.to_tenant = query.to_tenant.clone();
        candidates.as_of = query.as_of.clone();
        candidates.action = query.action.clone();
        if query.combination_of.is_empty()
            && let Some(Filter { expression: Some(own), .. }) = &query.filter
            && !depends_on_authorization(own)
        {
            candidates = candidates.filter(own.clone());
        }
        let mut candidates = candidates.filter(filter);
        candidates.select = Some(candidates.resource.attribute_names());
        if let Some(changeset) = self.opts.atomic_changeset.as_deref() {
            // The statement that writes the records can not run the checks.
            candidates = recheck::locked(candidates, changeset);
        }
        let candidates = crate::actions::read::handle_multitenancy(candidates)?;
        let scope = calc_scope(self.actor, &candidates, &query.context, self.opts);
        let found = run_authorized_query(candidates.clone(), &scope.expand())??;
        let allowed = check_records(current, Some(&candidates), found.clone(), self.opts)?;
        let key = candidates.resource.primary_key();
        let keys: std::collections::HashSet<Map> =
            allowed.iter().map(Record::primary_key).collect();
        let denied: Vec<Record> =
            found.into_iter().filter(|record| !keys.contains(&record.primary_key())).collect();
        Ok(CheckedRecords {
            allowed: pkey_filter(&allowed, key),
            denied: pkey_filter(&denied, key),
        })
    }

    /// Looks whether the records that are acted upon are allowed.
    fn run_queries(
        &self,
        query: Query,
        consulted: Vec<Consulted>,
        needs_transaction: bool,
    ) -> Result<Checked> {
        match &*self.subject {
            Subject::Query(subject) => match &self.opts.data {
                Some(data) => self.check_data(subject, query, data, &consulted),
                None => Ok(Checked::Query(Box::new(query))),
            },
            Subject::Changeset(changeset)
                if matches!(changeset.action_type, ActionType::Update | ActionType::Destroy) =>
            {
                if needs_transaction && self.has_to_wait_for_transaction(changeset)? {
                    return Ok(Checked::InTransaction(Box::new(query), consulted));
                }
                let runs =
                    Opts::is_true(self.opts.alter_source) && !self.opts.pre_flight.unwrap_or(true);
                let query = if runs { recheck::locked(query, changeset) } else { query };
                let is_locked = query.lock.is_some();
                let found = find_record(
                    changeset,
                    query.clone(),
                    self.actor,
                    self.opts,
                    Some(self.domain),
                )?;
                Ok(match found {
                    None => Checked::Maybe,
                    Some(Ok(true)) if !is_locked => {
                        Checked::UntilWritten(Box::new(query), consulted)
                    }
                    Some(Ok(true)) => Checked::Yes,
                    Some(Ok(false)) => self.no(|| forbidden(&consulted)),
                    // A check that can not run at all is a mistake, and not an answer.
                    Some(Err(error)) if error.class() == ErrorClass::Framework => {
                        return Err(error);
                    }
                    Some(Err(error)) => self.no(|| error),
                })
            }
            subject => {
                let subject = subject.as_ref();
                let mut error = AshError::new(ErrorKind::CannotFilterCreates)
                    .resource(subject.resource())
                    .with("action", self.action_name());
                if let Some(filter) = query.filter.and_then(|f| f.expression) {
                    error = error.with("filter", Value::expr(filter));
                }
                Err(error)
            }
        }
    }

    /// Whether all of the given records are among the ones that can be read.
    fn check_data(
        &self,
        subject: &Query,
        query: Query,
        data: &[Record],
        consulted: &[Consulted],
    ) -> Result<Checked> {
        let key = query.resource.primary_key();
        if data.iter().any(|record| key.iter().any(|name| record.value(*name).is_nil())) {
            return Ok(Checked::Maybe);
        }
        let mut query = select_for_authorize_results(query)
            .filter(pkey_filter(data, key))
            .set_tenant(subject.tenant.clone());
        query.domain = query.domain.or(Some(self.domain));
        let scope = calc_scope(self.actor, &query, &subject.context, self.opts);
        let results = run_authorized_query(query, &scope)??;
        Ok(if results.len() == data.len() {
            Checked::Yes
        } else {
            self.no(|| forbidden(consulted))
        })
    }

    /// Runtime checks of updates and destroys have to see the record inside of the transaction of
    /// the action.
    fn has_to_wait_for_transaction(&self, changeset: &Changeset) -> Result<bool> {
        let resource = changeset.resource;
        let transaction = changeset.action.as_ref().and_then(|a| a.transaction);
        if !Opts::is_true(self.opts.alter_source)
            || data_layer::in_transaction(resource)
            || !data_layer::can(resource, Feature::Transact)
            || transaction == Some(false)
            || changeset.private.without_transaction
        {
            return Ok(false);
        }
        if !changeset.before_transaction.is_empty() || !changeset.around_transaction.is_empty() {
            return Err(AshError::framework(format!(
                "Cannot run runtime policy checks for {resource:?}.{}\n\n\
                 Runtime checks (`access_type :runtime`) on update and destroy actions are \
                 evaluated inside the\naction's transaction, but this changeset has \
                 `before_transaction` or `around_transaction` hooks,\nwhich run outside of the \
                 transaction and would run before authorization.\n\n\
                 Either remove those hooks, wrap the action in a transaction yourself (e.g \
                 `Ash.transaction/2`),\nor restructure the policy to use only filter and/or \
                 strict checks.\n",
                self.action_name()
            )));
        }
        Ok(true)
    }

    /// Applies what was found out to the subject.
    fn finish(&self, checked: Checked) -> Result<Authorization> {
        let base_query = self.opts.base_query.clone();
        let (subject, query) = match checked {
            Checked::No(error) => return Ok(Authorization::No(error)),
            Checked::Maybe => return Ok(Authorization::Maybe),
            Checked::AfterCreate(pending) => {
                let changeset = self.changeset()?;
                let changeset = check_after_create(changeset, self.actor, self.opts, pending)?;
                if !Opts::is_true(self.opts.alter_source) {
                    return Ok(Authorization::Yes(Altered::default()));
                }
                (changeset.into(), base_query)
            }
            _ if !Opts::is_true(self.opts.alter_source) => {
                return Ok(Authorization::Yes(Altered::default()));
            }
            Checked::Yes => (self.subject.as_ref().clone(), base_query),
            Checked::Query(query) => match &*self.subject {
                Subject::Query(_) => (Subject::Query(query), None),
                subject => (subject.clone(), Some(query)),
            },
            Checked::InTransaction(query, consulted) => {
                let changeset = self.changeset()?;
                let changeset = check_in_transaction(
                    changeset,
                    self.actor.clone(),
                    self.opts,
                    *query,
                    self.domain,
                    consulted,
                );
                (changeset.into(), base_query)
            }
            Checked::UntilWritten(query, consulted) => {
                let mut changeset = self.changeset()?;
                changeset.private.recheck = Some(Arc::new(recheck::Recheck {
                    subject: self.subject.clone(),
                    query: *query,
                    actor: self.actor.clone(),
                    opts: Opts { tracer: self.opts.tracer.clone(), ..Opts::default() },
                    domain: self.domain,
                    consulted,
                }));
                (changeset.into(), base_query)
            }
        };
        let mut altered = Altered { subject: Some(subject), query };
        for &authorizer in self.resource().authorizers() {
            altered = self.alter(altered, authorizer)?;
        }
        Ok(Authorization::Yes(altered))
    }
    fn changeset(&self) -> Result<Changeset> {
        self.subject
            .as_ref()
            .clone()
            .into_changeset()
            .ok_or_else(|| AshError::framework("only changesets are checked after the action"))
    }

    /// Lets an authorizer change the subject and the query, to hide fields for example.
    fn alter(&self, altered: Altered, authorizer: &'static dyn Authorizer) -> Result<Altered> {
        let Altered { subject, query } = altered;
        let Some(subject) = subject else { return Ok(Altered { subject, query }) };
        match subject {
            Subject::ActionInput(_) => Ok(Altered { subject: Some(subject), query }),
            Subject::Query(own) => {
                let state = self.initial_state(authorizer)?;
                let own = self.alter_query(*own, None, authorizer, state)?;
                Ok(Altered { subject: Some(own.into()), query })
            }
            // What a batch of updates or destroys returns is read with a query of its own.
            Subject::Changeset(changeset)
                if changeset.private.is_in_batch()
                    && changeset.action_type != ActionType::Create =>
            {
                Ok(Altered { subject: Some(Subject::Changeset(changeset)), query })
            }
            Subject::Changeset(changeset) => {
                let state = self.initial_state(authorizer)?;
                let context = AuthorizerContext {
                    subject: Some(Arc::new(Subject::Changeset(changeset.clone()))),
                    ..self.context()
                };
                let (subject, state) = authorizer
                    .add_calculations(Subject::Changeset(changeset), state, &context)
                    .map_err(without_input_kind)?;
                let query = match (query, subject.as_ref().as_changeset()) {
                    (Some(query), Some(changeset)) => {
                        let changeset = Arc::new(changeset.clone());
                        Some(Box::new(self.alter_query(
                            *query,
                            Some(changeset),
                            authorizer,
                            state,
                        )?))
                    }
                    (query, _) => query,
                };
                Ok(Altered { subject: Some(subject), query })
            }
        }
    }
    fn alter_query(
        &self,
        query: Query,
        changeset: Option<Arc<Changeset>>,
        authorizer: &'static dyn Authorizer,
        state: AuthorizerState,
    ) -> Result<Query> {
        let context = AuthorizerContext {
            subject: Some(Arc::new(query.clone().into())),
            changeset,
            ..self.context()
        };
        let (subject, _) = authorizer.add_calculations(query.into(), state.clone(), &context)?;
        let mut query = subject
            .into_query()
            .ok_or_else(|| AshError::framework("add_calculations changed the kind of subject"))?;
        if let Some(filter) = authorizer.alter_filter(query.filter.take(), &state, &context)? {
            let expression = match &filter.expression {
                Some(expression) => Some(self.prepare_filter(expression)?),
                None => None,
            };
            query.filter = Some(Filter { expression, ..filter });
        }
        query.sort = authorizer.alter_sort(std::mem::take(&mut query.sort), &state, &context)?;
        Ok(query)
    }
}

/// Checks the records of a query with an authorizer once they are loaded. The ones that are not
/// allowed are left out, or an error, like with a filter.
fn add_runtime_check(query: &mut Query, consulted: Consulted, opts: &Opts) {
    let is_error = opts.filter_with == Some(AuthorizeWith::Error);
    let opts = Opts { tracer: opts.tracer.clone(), ..Opts::default() };
    query.authorize_results.insert(
        0,
        Arc::new(move |query: &Query, records: Vec<Record>| {
            let count = records.len();
            let allowed = check_records(&consulted, Some(query), records, &opts)?;
            if is_error && allowed.len() < count {
                return Err(consulted.exception(ForbiddenReason::Forbidden));
            }
            Ok(allowed)
        }),
    );
}
fn check_records(
    consulted: &Consulted,
    query: Option<&Query>,
    records: Vec<Record>,
    opts: &Opts,
) -> Result<Vec<Record>> {
    let mut context = consulted.context.with_data(records.clone());
    let own = context.subject.clone();
    if let Some(query) = query {
        if let Some(Subject::Changeset(changeset)) = own.as_deref() {
            context.changeset = Some(Arc::new((**changeset).clone()));
        }
        context.subject = Some(Arc::new(query.clone().into()));
    }
    let Some(subject) = own.or_else(|| context.subject.clone()) else { return Ok(records) };
    let checked = span(&subject, "runtime_check", opts, || {
        consulted.authorizer.check(&consulted.state, &context)
    });
    match checked {
        CheckResult::Authorized => Ok(records),
        CheckResult::Data(records) => Ok(records),
        CheckResult::Forbidden(state) => {
            Err(consulted.authorizer.exception(ForbiddenReason::Forbidden, &state))
        }
        CheckResult::Error(error) => Err(error),
    }
}

/// Runs a query of which only the number of records matters. The outer error is one of the data
/// layer, the inner one comes from the checks on the records.
fn run_authorized_query(query: Query, scope: &CalcScope) -> Result<Result<Vec<Record>>> {
    let mut query = add_calc_context_to_query(query, scope)?;
    let hooks = std::mem::take(&mut query.authorize_results);
    let data_layer_query = query.data_layer_query()?;
    let resource = query.resource;
    let results = data_layer_result(data_layer::run_query(data_layer_query, resource))?;
    query.authorize_results = hooks;
    Ok(run_authorize_results(&query, results))
}
/// The scope of a query that only finds out whether records are allowed.
fn calc_scope(actor: &Value, query: &Query, source_context: &Map, opts: &Opts) -> CalcScope {
    CalcScope {
        actor: Some(actor.clone()),
        authorize: true,
        tenant: query.tenant.clone(),
        tracer: opts.tracer.clone(),
        domain: query.domain,
        parent_stack: parent_stack(query),
        source_context: source_context.clone(),
        ..CalcScope::default()
    }
}

/// Whether the query finds the record of a changeset. `None` when the record has no primary key
/// yet, and `Err` inside when a check on the record failed.
fn find_record(
    changeset: &Changeset,
    mut query: Query,
    actor: &Value,
    opts: &Opts,
    domain: Option<Domain>,
) -> Result<Option<Result<bool>>> {
    let Some(record) = changeset.data_record() else { return Ok(None) };
    let key = changeset.resource.primary_key();
    if key.iter().any(|name| record.value(*name).is_nil()) {
        return Ok(None);
    }
    if let Some(Filter { expression: Some(expression), .. }) = &mut query.filter {
        *expression = fill_from_changeset(expression, actor, changeset)?;
    }
    let mut query = select_for_authorize_results(query)
        .filter(pkey_filter(std::slice::from_ref(record), key))
        .set_tenant(changeset.tenant.clone());
    query.domain = query.domain.or(domain);
    let scope = calc_scope(actor, &query, &changeset.context, opts);
    Ok(Some(run_authorized_query(query, &scope)?.map(|records| !records.is_empty())))
}

/// Replaces the templates in a filter with the values of a changeset.
fn fill_from_changeset(expr: &Expr, actor: &Value, changeset: &Changeset) -> Result<Expr> {
    let arguments = Map::from(&changeset.arguments);
    fill_template(
        expr,
        &TemplateOpts {
            actor: Some(actor),
            tenant: changeset.to_tenant.as_ref(),
            args: Some(&arguments),
            context: Some(&changeset.context),
            private: Some(&changeset.private),
            changeset: Some(changeset),
            as_of: None,
        },
    )
}

/// The records are only counted, unless they are checked: then the checks have to see all
/// attributes, including the ones that are not selected by default.
fn select_for_authorize_results(mut query: Query) -> Query {
    query.select = Some(if query.authorize_results.is_empty() {
        vec![]
    } else {
        query.resource.attribute_names()
    });
    query
}

/// Whether a filter only says what it means for the actor once authorizers have changed it, or
/// fails for records that they do not allow.
fn depends_on_authorization(filter: &Expr) -> bool {
    filter.any(&mut |expr| match expr {
        Expr::Ref(reference) => reference.input,
        Expr::Exists(exists) => exists.input,
        Expr::Call(call) => call.name == "error",
        Expr::Function(function) => function.func.name() == "error",
        _ => false,
    })
}

/// Matches exactly the given records (`Ash.pkey_filter/2`).
pub(crate) fn pkey_filter(records: &[Record], key: &[Atom]) -> Expr {
    match key {
        [name] => Expr::field(*name).is_in(Value::list(records.iter().map(|r| r.value(*name)))),
        names => records
            .iter()
            .map(|record| {
                names
                    .iter()
                    .map(|name| Expr::field(*name).eq(record.value(*name)))
                    .reduce(Expr::and)
                    .unwrap_or(Expr::Value(Value::Bool(true)))
            })
            .reduce(Expr::or)
            .unwrap_or(Expr::Value(Value::Bool(false))),
    }
}

/// Adds the runtime checks of an update or destroy as the first thing that happens in its
/// transaction.
fn check_in_transaction(
    changeset: Changeset,
    actor: Value,
    opts: &Opts,
    query: Query,
    domain: Domain,
    consulted: Vec<Consulted>,
) -> Changeset {
    let opts = Opts { tracer: opts.tracer.clone(), ..Opts::default() };
    let mut changeset = changeset;
    changeset.before_action.insert(
        0,
        Arc::new(move |changeset: Changeset| {
            // `transaction: false` can still be given when the action is run.
            let error = if !data_layer::in_transaction(changeset.resource) {
                Some(AshError::framework(format!(
                    "Cannot run runtime policy checks for {:?}.{}\n\n\
                     Runtime checks (`access_type :runtime`) on update and destroy actions must be \
                     evaluated inside\nthe action's transaction, but the action is not running in \
                     a transaction.\n",
                    changeset.resource,
                    changeset.action.as_ref().map_or(atom!("nil"), |a| a.name)
                )))
            } else {
                let query = recheck::locked(query.clone(), &changeset);
                match find_record(&changeset, query, &actor, &opts, Some(domain)) {
                    Ok(Some(Ok(true))) => None,
                    Ok(Some(Err(error))) | Err(error) => Some(error),
                    Ok(Some(Ok(false)) | None) => Some(forbidden(&consulted)),
                }
            };
            BeforeAction::from(match error {
                Some(error) => changeset.add_error(error),
                None => changeset,
            })
        }),
    );
    changeset
}

/// The error of a create that has to be checked after the insert, but can not be rolled back.
pub(crate) fn cannot_filter_creates(resource: Resource, action: Option<Atom>) -> AshError {
    AshError::new(ErrorKind::CannotFilterCreates).resource(resource).with("action", action)
}
/// Checks the record of a create after it was inserted, inside of the transaction, so that it can
/// be rolled back.
fn check_after_create(
    mut changeset: Changeset,
    actor: &Value,
    opts: &Opts,
    pending: Vec<PendingCreate>,
) -> Result<Changeset> {
    let resource = changeset.resource;
    let action = changeset.action.clone();
    let name = action.as_ref().map(|a| a.name);
    let cannot_filter = move || cannot_filter_creates(resource, name);
    if !data_layer::can(resource, Feature::Transact)
        || action.as_ref().is_some_and(|a| a.transaction == Some(false))
    {
        return Err(cannot_filter());
    }
    let hooks_outside_of_transaction =
        !changeset.before_transaction.is_empty() || !changeset.around_transaction.is_empty();
    if hooks_outside_of_transaction
        && !action.as_ref().is_some_and(|a| a.allow_post_action_authorization)
    {
        return Err(cannot_filter().with("reason", atom!("non_transactional_hooks")));
    }
    let opts = Opts { tracer: opts.tracer.clone(), ..Opts::default() };
    for pending in pending {
        let (actor, opts, cannot_filter) = (actor.clone(), opts.clone(), cannot_filter);
        changeset.authorize_results.insert(
            0,
            Arc::new(move |changeset: &Changeset, records: Vec<Record>| {
                // Bulk creates can be told not to use a transaction.
                if !data_layer::in_transaction(resource) {
                    return Err(cannot_filter());
                }
                records.into_iter().try_fold(vec![], |mut allowed, record| {
                    allowed.push(check_created(&pending, changeset, record, &actor, &opts)?);
                    Ok(allowed)
                })
            }),
        );
    }
    Ok(changeset)
}
fn check_created(
    pending: &PendingCreate,
    changeset: &Changeset,
    record: Record,
    actor: &Value,
    opts: &Opts,
) -> Result<Record> {
    let forbidden = || pending.consulted.exception(ForbiddenReason::Forbidden);
    if let Some(filter) = &pending.filter
        && !filter.is_true()
    {
        let source = crate::policy::authorizer::MatchSource {
            resource: changeset.resource,
            domain: changeset.domain,
            actor,
            subject: Some(changeset.into()),
            action: changeset.action.as_deref(),
            tracer: opts.tracer.clone(),
        };
        let records = std::slice::from_ref(&record);
        if crate::policy::authorizer::records_matching(records, filter, &source)?.is_empty() {
            return Err(forbidden());
        }
    }
    if !pending.check {
        return Ok(record);
    }
    let mut consulted = pending.consulted.clone();
    consulted.context.subject = Some(Arc::new(changeset.clone().into()));
    let checked = check_records(&consulted, None, vec![record], &Opts::default())?;
    checked.into_iter().next().ok_or_else(forbidden)
}

// ----------------------------------------------------------------------------- Building subjects

/// Rejects an actor that was read as of another instant than the one that is authorized: the
/// decision would mix the state of two points in time.
fn check_actor_as_of(actor: &Value, opts: &Opts) -> Result<()> {
    let Some(as_of @ Value::DateTime(_)) = opts.as_of.as_ref().and_then(|a| a.write_instant())
    else {
        return Ok(());
    };
    let own = actor.as_record().and_then(|record| record.get_metadata("as_of"));
    match own {
        Some(own @ Value::DateTime(_)) if *own != as_of => Err(AshError::framework(format!(
            "Mismatched `as_of` between the actor and the authorization request.\n\n\
             The actor was fetched as of {own:?}, but authorization was requested\n\
             as of {as_of:?}. An actor's attributes are trusted as provided, while data is\n\
             read as of the query's instant — mixing two different instants yields inconsistent\n\
             authorization decisions.\n\n\
             Fetch the actor as of the same instant you are authorizing:\n\n    \
             actor = Ash.get!(Resource, id, as_of: as_of)\n\n\
             See the \"Authorization\" section of the \"Temporal Resources\" guide.\n"
        ))),
        _ => Ok(()),
    }
}

fn check_domain(domain: Domain, resource: Resource) -> Result<()> {
    if domain.accepts(resource) {
        return Ok(());
    }
    Err(AshError::new(ErrorKind::ResourceNotAllowed).resource(resource).with("domain", domain))
}

/// Applies the action to the subject, with the actor, tenant and context from the options.
fn build_subject(
    subject: Checkable,
    domain: Domain,
    actor: &Value,
    opts: &mut Opts,
) -> Result<Subject> {
    let pre_flight = opts.pre_flight.unwrap_or(true);
    let (subject, action, input) = match subject {
        Checkable::Subject(subject) => {
            return Ok(apply_opts(*subject, actor, pre_flight, opts));
        }
        Checkable::SubjectAction { subject, action, input } => (*subject, action, input),
        Checkable::Action { resource, action, input } => {
            let action_type = find_action(resource, action)?.type_;
            let subject = match action_type {
                ActionType::Read => Query::new(resource).into(),
                ActionType::Action => ActionInput::new(resource).into(),
                ActionType::Create => Changeset::new(resource).into(),
                ActionType::Update | ActionType::Destroy => {
                    // Only the first record: an update or destroy is always about a single one.
                    let data = opts.data.as_ref().and_then(|data| data.first().cloned());
                    Changeset::new(data.unwrap_or_else(|| Record::new(resource))).into()
                }
            };
            (subject, action, input)
        }
        Checkable::Record { record, action, input } => {
            let resource = record.resource;
            let subject = match find_action(resource, action)?.type_ {
                ActionType::Read => {
                    opts.data.get_or_insert_with(|| vec![*record]);
                    Query::new(resource).into()
                }
                ActionType::Action => ActionInput::new(resource).into(),
                ActionType::Create => Changeset::new(resource).into(),
                ActionType::Update | ActionType::Destroy => {
                    Changeset::new(Initial::Record(record)).into()
                }
            };
            (subject, action, input)
        }
    };
    let action_opts = Opts {
        domain: Some(domain),
        actor: Some(actor.clone()),
        tenant: opts.tenant.clone(),
        as_of: opts.as_of.clone(),
        context: opts.context.clone(),
        ..Opts::default()
    };
    let mut subject = subject;
    // Changes and validations can ask for this while the action is applied.
    private_mut(&mut subject).pre_flight_authorization = pre_flight;
    let subject: Subject = match subject {
        Subject::Query(query) => query.for_read(action, input, action_opts).into(),
        Subject::ActionInput(own) => own.with_action(action, input, action_opts).into(),
        Subject::Changeset(changeset) => {
            Changeset::for_action(*changeset, action, input, action_opts).into()
        }
    };
    Ok(apply_opts(subject, actor, pre_flight, opts))
}
fn find_action(resource: Resource, name: Atom) -> Result<&'static crate::Action> {
    resource
        .action(name)
        .map(|action| &**action)
        .ok_or_else(|| AshError::framework(format!("No such action {name} on {resource:?}")))
}

fn apply_opts(subject: Subject, actor: &Value, pre_flight: bool, opts: &Opts) -> Subject {
    macro_rules! apply {
        ($subject:expr) => {{
            let mut subject = *$subject;
            if let Some(tenant) = opts.tenant.as_ref().filter(|tenant| !tenant.is_nil()) {
                subject = subject.set_tenant(tenant.clone());
            }
            if let Some(as_of) = &opts.as_of {
                subject = subject.as_of(as_of.clone());
            }
            if let Some(context) = &opts.context {
                subject = subject.set_context(context.clone());
            }
            subject.private.actor = Some(actor.clone());
            subject.private.pre_flight_authorization = pre_flight;
            subject.into()
        }};
    }
    match subject {
        Subject::Query(query) => apply!(query),
        Subject::Changeset(changeset) => apply!(changeset),
        Subject::ActionInput(input) => apply!(input),
    }
}

fn private_mut(subject: &mut Subject) -> &mut crate::changeset::PrivateContext {
    match subject {
        Subject::Query(query) => &mut query.private,
        Subject::Changeset(changeset) => &mut changeset.private,
        Subject::ActionInput(input) => &mut input.private,
    }
}
fn set_domain(subject: &mut Subject, domain: Domain) {
    let own = match subject {
        Subject::Query(query) => &mut query.domain,
        Subject::Changeset(changeset) => &mut changeset.domain,
        Subject::ActionInput(input) => &mut input.domain,
    };
    *own = Some(domain);
}

/// Forgets everything that is loaded on a record except for its attributes.
fn only_attributes(record: &mut Record) {
    let resource = record.resource;
    for (name, default) in resource.default_fields() {
        if resource.attribute(*name).is_none() {
            record.fields.insert(*name, default.clone());
        }
    }
    record.calculations = Map::new();
    record.aggregates = Map::new();
}

fn span<T>(subject: &Subject, operation: &'static str, opts: &Opts, f: impl FnOnce() -> T) -> T {
    match subject {
        Subject::Query(query) => authorization_span(&**query, operation, opts, f),
        Subject::Changeset(changeset) => authorization_span(&**changeset, operation, opts, f),
        Subject::ActionInput(input) => authorization_span(&**input, operation, opts, f),
    }
}
