//! The interface of authorizers. The built in one is [`crate::policy::PolicyAuthorizer`].
//!
//! Add authorizers to the `authorizers` of a resource. Every authorizer has to allow a request.

use crate::expr::{BoolOp, Expr};
use crate::filter::{Filter, optimized};
use crate::sort::Sort;
use crate::{
    Action, AshError, Atom, Changeset, Domain, ErrorClass, ErrorKind, Opts, Record, Resource,
    Result, Subject, Value,
};
use std::any::Any;
use std::sync::Arc;

/// The state of an authorizer for one request. Only the authorizer that created it knows what is
/// inside.
pub type AuthorizerState = Arc<dyn Any + Send + Sync>;

/// The outcome of the strict check, before any data is loaded.
pub enum StrictCheckResult {
    Authorized(AuthorizerState),
    /// Continue with [`Authorizer::check`] when there is data.
    Continue(AuthorizerState),
    /// Authorized for the records that match the filter.
    Filter(Expr, AuthorizerState),
    /// Combines `Filter` and `Continue`.
    FilterAndContinue(Expr, AuthorizerState),
    /// Like `FilterAndContinue`, but the records can be checked at any time, also outside of a
    /// transaction. Where nobody will see the records, such as in aggregates, the ones that match
    /// are read and checked before.
    FilterAndCheck(Expr, AuthorizerState),
    /// Errors of class forbidden mean that the request is forbidden, others that the check failed.
    Error(AshError),
}
/// The outcome of the runtime check.
pub enum CheckResult {
    Authorized,
    /// Authorized for these records.
    Data(Vec<Record>),
    Forbidden(AuthorizerState),
    Error(AshError),
}
/// Whether a field is visible.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldAccess {
    Allowed(bool),
    /// Visible on the records that match.
    Filter(Expr),
}
impl FieldAccess {
    /// Visible only when both allow it.
    pub fn and(self, other: FieldAccess) -> FieldAccess {
        match (self, other) {
            (FieldAccess::Allowed(false), _) | (_, FieldAccess::Allowed(false)) => {
                FieldAccess::Allowed(false)
            }
            (FieldAccess::Allowed(true), other) => other,
            (own, FieldAccess::Allowed(true)) => own,
            (FieldAccess::Filter(left), FieldAccess::Filter(right)) => {
                FieldAccess::Filter(optimized(BoolOp::And, left, right))
            }
        }
    }
}
/// Why [`Authorizer::exception`] is called.
#[derive(Clone, Debug, PartialEq)]
pub enum ForbiddenReason {
    Forbidden,
    /// The decision depends on data that is not available.
    MustPassStrictCheck,
    ChangesetDoesntMatchFilter(Expr),
}

/// What an authorizer gets to see.
#[derive(Clone, Default)]
pub struct AuthorizerContext {
    /// The query, changeset or action input that is authorized.
    pub subject: Option<Arc<Subject>>,
    /// The changeset that is applied to the records of a query, when `subject` is that query.
    pub changeset: Option<Arc<Changeset>>,
    pub domain: Option<Domain>,
    /// The records to check, for [`Authorizer::check`].
    pub data: Option<Vec<Record>>,
}
impl AuthorizerContext {
    pub fn new(subject: impl Into<Subject>) -> Self {
        let subject = subject.into();
        let domain = subject.as_ref().domain();
        AuthorizerContext { subject: Some(Arc::new(subject)), changeset: None, domain, data: None }
    }
    pub fn with_data(&self, data: Vec<Record>) -> Self {
        AuthorizerContext { data: Some(data), ..self.clone() }
    }
}

/// Decides whether an action may run, and on which data.
#[allow(unused_variables)]
pub trait Authorizer: Send + Sync + 'static {
    fn name(&self) -> Atom;
    /// The extension whose [project tasks](crate::tasks) belong to the authorizer.
    fn extension(&self) -> Option<&'static dyn crate::resource::Extension> {
        None
    }
    fn initial_state(
        &self,
        actor: &Value,
        resource: Resource,
        action: &Arc<Action>,
        domain: Option<Domain>,
    ) -> AuthorizerState;
    /// Decides without looking at data. Should be cheap.
    fn strict_check(
        &self,
        state: AuthorizerState,
        context: &AuthorizerContext,
    ) -> StrictCheckResult;
    /// Decides for the records in the context, after [`StrictCheckResult::Continue`].
    fn check(&self, state: &AuthorizerState, context: &AuthorizerContext) -> CheckResult;
    /// Whether [`Authorizer::strict_check`] can answer [`StrictCheckResult::FilterAndCheck`]. Then a
    /// single statement that writes many records runs in a transaction, which locks them for the
    /// checks, when the data layer supports that.
    fn checks_records(&self, resource: Resource, domain: Option<Domain>) -> bool {
        false
    }
    /// Rewrites a filter, for example to respect field policies.
    fn alter_filter(
        &self,
        filter: Option<Filter>,
        state: &AuthorizerState,
        context: &AuthorizerContext,
    ) -> Result<Option<Filter>> {
        Ok(filter)
    }
    fn alter_sort(
        &self,
        sort: Sort,
        state: &AuthorizerState,
        context: &AuthorizerContext,
    ) -> Result<Sort> {
        Ok(sort)
    }
    /// Adds calculations to what is loaded, for example to find out which fields are visible.
    fn add_calculations(
        &self,
        subject: Subject,
        state: AuthorizerState,
        context: &AuthorizerContext,
    ) -> Result<(Subject, AuthorizerState)> {
        Ok((subject, state))
    }
    /// A part of the behaviour in Elixir, where nothing calls it. Neither does anything here.
    fn alter_results(
        &self,
        state: &AuthorizerState,
        records: Vec<Record>,
        context: &AuthorizerContext,
    ) -> Result<Vec<Record>> {
        Ok(records)
    }
    /// Applies field level authorization to records that did not come from a read. See
    /// [`apply_field_level_auth`].
    fn apply_field_level_auth(
        &self,
        resource: Resource,
        records: Vec<Record>,
        opts: &Opts,
    ) -> Result<Vec<Record>> {
        Ok(records)
    }
    /// Which of the fields are visible, without looking at records. The result has an entry for
    /// every field.
    fn evaluate_field_policies(
        &self,
        subject: &Subject,
        fields: &[Atom],
        actor: &Value,
        domain: Option<Domain>,
    ) -> Result<Vec<(Atom, FieldAccess)>> {
        Ok(fields.iter().map(|f| (*f, FieldAccess::Allowed(true))).collect())
    }
    /// Fields that this authorizer may hide.
    fn protected_fields(&self, resource: Resource) -> Vec<Atom> {
        vec![]
    }
    /// The error for a request that is not allowed.
    fn exception(&self, reason: ForbiddenReason, state: &AuthorizerState) -> AshError {
        match reason {
            ForbiddenReason::MustPassStrictCheck => AshError::new(ErrorKind::MustPassStrictCheck),
            _ => forbidden_error(vec![]),
        }
    }
}

impl std::fmt::Debug for dyn Authorizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name())
    }
}

/// `Ash.Error.Forbidden`: the class error, also when there is nothing in it.
pub fn forbidden_error(errors: Vec<AshError>) -> AshError {
    let mut error = AshError::new(ErrorKind::Class);
    let data = error.data_mut();
    data.class = ErrorClass::Forbidden;
    data.errors = errors;
    error
}

/// Replaces the fields that the actor may not see with [`Value::ForbiddenField`], on records that
/// are already in memory, for example because a generic action returns them. Records that come out
/// of a read action do not need this.
///
/// Uses the options `actor`, `tenant`, `domain`, `context`, and `for_fields` to only look at some
/// fields.
pub fn apply_field_level_auth(
    resource: Resource,
    records: Vec<Record>,
    opts: &Opts,
) -> Result<Vec<Record>> {
    resource.authorizers().iter().try_fold(records, |records, authorizer| {
        authorizer.apply_field_level_auth(resource, records, opts)
    })
}

/// Which of the fields the actor can see in the context of the action of `subject`. A field is
/// only visible when every authorizer allows it.
pub fn evaluate_field_policies(
    subject: &Subject,
    fields: &[Atom],
    actor: &Value,
    domain: Option<Domain>,
) -> Result<Vec<(Atom, FieldAccess)>> {
    let mut results: Vec<(Atom, FieldAccess)> =
        fields.iter().map(|f| (*f, FieldAccess::Allowed(true))).collect();
    for authorizer in subject.as_ref().resource().authorizers() {
        for (field, access) in authorizer.evaluate_field_policies(subject, fields, actor, domain)? {
            for (_, result) in results.iter_mut().filter(|(name, _)| *name == field) {
                *result = result.clone().and(access.clone());
            }
        }
    }
    Ok(results)
}
