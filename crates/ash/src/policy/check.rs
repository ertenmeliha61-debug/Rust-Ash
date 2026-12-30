//! Checks: the building blocks of policies.
//!
//! Most checks are simple to write as one of these:
//!
//! * [`SimpleCheck`]: decided by looking at the actor and the request.
//! * [`FilterCheck`]: decided by a filter on the records.
//!
//! Implement [`Check`] for full control. The built in checks are in [`super::checks`].

use super::AccessType;
use super::authorizer::PolicyState;
use crate::expr::Expr;
use crate::filter::{HydrateContext, hydrate_refs};
use crate::{Atom, Keyword, Map, Record, Resource, Result, Value};
use ash_sat::Expression;
use std::any::Any;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckType {
    /// Decided before data is loaded.
    Simple,
    /// Decided by filtering the data.
    Filter,
    /// Decided by looking at the data.
    Manual,
}
/// The result of a strict check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    True,
    False,
    Unknown,
}
impl From<bool> for CheckOutcome {
    fn from(value: bool) -> Self {
        if value { CheckOutcome::True } else { CheckOutcome::False }
    }
}
impl CheckOutcome {
    pub fn as_bool(self) -> Option<bool> {
        match self {
            CheckOutcome::True => Some(true),
            CheckOutcome::False => Some(false),
            CheckOutcome::Unknown => None,
        }
    }
}

/// Identifies a check and its options. Checks with equal keys are the same fact to the solver.
#[derive(Clone)]
pub struct CheckKey {
    pub name: Atom,
    pub opts: Keyword,
    hash: u64,
}
impl CheckKey {
    pub fn new(name: Atom, opts: Keyword) -> Self {
        let mut hasher = DefaultHasher::new();
        name.hash(&mut hasher);
        opts.hash(&mut hasher);
        CheckKey { name, opts, hash: hasher.finish() }
    }
}
impl PartialEq for CheckKey {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && self.name == other.name && self.opts == other.opts
    }
}
impl Eq for CheckKey {}
impl Hash for CheckKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state)
    }
}
impl PartialOrd for CheckKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for CheckKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.name.cmp(&other.name).then_with(|| self.opts.cmp(&other.opts))
    }
}
impl fmt::Debug for CheckKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{{{}, {:?}}}", self.name, self.opts)
    }
}

/// A condition on who does what. Implement [`SimpleCheck`] or [`FilterCheck`] unless you need
/// full control.
///
/// Checks should not have side effects: they run when the answer is needed, which can be never.
#[allow(unused_variables)]
pub trait Check: Send + Sync + 'static {
    /// The name. Together with [`Check::opts`] it identifies the check.
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    /// The options. They must tell apart checks that can give different answers.
    fn opts(&self) -> Keyword {
        Keyword::new()
    }
    /// Validates the options, when the resource is defined.
    fn init(&self) -> Result<()> {
        Ok(())
    }
    fn check_type(&self) -> CheckType {
        CheckType::Manual
    }
    /// Shown in policy breakdowns.
    fn describe(&self) -> String;
    /// Decides the check without data. Should be cheap, and not call anything external.
    fn strict_check(&self, actor: &Value, state: &PolicyState) -> Result<CheckOutcome>;
    /// The filter that selects the records for which the check passes. Only used for checks of
    /// type [`CheckType::Filter`]. `None` when it can not be expressed as a filter: then
    /// [`Check::check`] decides once there is data, for creates inside of the transaction.
    fn auto_filter(&self, actor: &Value, state: &PolicyState) -> Result<Option<Expr>> {
        Ok(None)
    }
    /// The filter for the records for which the check does not pass. Defaults to the negation of
    /// `auto_filter`.
    fn auto_filter_not(&self, actor: &Value, state: &PolicyState) -> Result<Option<Expr>> {
        self.auto_filter(actor, state)?.map(|filter| negation(filter, state)).transpose()
    }
    /// The records for which the check passes. For policies with the access type
    /// [`AccessType::Runtime`]. With `forbid_if` and `authorize_unless`, the returned records are
    /// the forbidden ones.
    fn check(
        &self,
        actor: &Value,
        records: Vec<Record>,
        context: &Map,
        state: &PolicyState,
    ) -> Result<Vec<Record>> {
        Err(crate::AshError::framework(format!(
            "`{}` can not check records: it does not implement `check`",
            self.name()
        )))
    }
    /// A description with the actual values filled in.
    fn expand_description(&self, actor: &Value, state: &PolicyState) -> Option<String> {
        None
    }
    /// Whether the expanded description replaces the basic one.
    fn prefer_expanded_description(&self) -> bool {
        false
    }
    /// Whether the check looks at the original data of a changeset.
    fn requires_original_data(&self, state: &PolicyState) -> bool {
        false
    }
    /// Rewrites the check in terms of other checks.
    fn simplify(&self, this: &CheckRef, resource: Resource) -> Expression<CheckRef> {
        Expression::Variable(this.clone())
    }
    /// Whether this check passing means that `other` passes as well.
    fn implies(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        this == other
    }
    /// Whether both checks can never pass together.
    fn conflicts(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        false
    }
    /// For downcasting.
    fn as_any(&self) -> Option<&dyn Any> {
        None
    }
}

/// The filter for the records that another filter is not true for. A filter that is known to be
/// `nil`, such as `^actor(:role) == :admin` without an actor, is not true for any of them.
pub(super) fn negation(filter: Expr, state: &PolicyState) -> Result<Expr> {
    let is_nil = hydrate_refs(&filter, &HydrateContext::new(state.resource))?.is_nil();
    Ok(if is_nil { true.into() } else { filter.not() })
}

/// A shared check, and how the policy it belongs to uses it.
#[derive(Clone)]
pub struct CheckRef {
    pub check: Arc<dyn Check>,
    /// Computed on first use, because options may refer to other resources.
    pub(super) key: Arc<OnceLock<CheckKey>>,
    /// The access type of the policy. Set when the policies of a resource are resolved.
    pub access_type: Option<AccessType>,
    /// Whether the check belongs to a field policy.
    pub field_policy: bool,
}
impl CheckRef {
    pub fn new(check: impl Check) -> Self {
        CheckRef::from_arc(Arc::new(check))
    }
    pub fn from_arc(check: Arc<dyn Check>) -> Self {
        CheckRef { check, key: Arc::default(), access_type: None, field_policy: false }
    }
    pub fn key(&self) -> &CheckKey {
        self.key.get_or_init(|| CheckKey::new(self.check.name(), self.check.opts()))
    }
    pub fn with_access_type(mut self, access_type: AccessType) -> CheckRef {
        self.access_type = Some(access_type);
        self
    }
    /// Another check, used by the same policy.
    pub fn replace(&self, check: impl Into<CheckRef>) -> CheckRef {
        CheckRef { access_type: self.access_type, field_policy: self.field_policy, ..check.into() }
    }
    /// The check as `T`, for checks that implement `T` directly, or [`SimpleCheck`] or
    /// [`FilterCheck`].
    pub fn downcast<T: 'static>(&self) -> Option<&T> {
        self.check.as_any()?.downcast_ref()
    }
}
impl<T: Check> From<T> for CheckRef {
    fn from(check: T) -> Self {
        CheckRef::new(check)
    }
}
impl From<&CheckRef> for CheckRef {
    fn from(check: &CheckRef) -> Self {
        check.clone()
    }
}
impl std::ops::Deref for CheckRef {
    type Target = dyn Check;
    fn deref(&self) -> &Self::Target {
        &*self.check
    }
}
impl PartialEq for CheckRef {
    fn eq(&self, other: &Self) -> bool {
        self.access_type == other.access_type
            && self.field_policy == other.field_policy
            && (Arc::ptr_eq(&self.key, &other.key) || self.key() == other.key())
    }
}
impl Eq for CheckRef {}
impl Hash for CheckRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state)
    }
}
impl PartialOrd for CheckRef {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for CheckRef {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key().cmp(other.key()).then_with(|| {
            (self.access_type, self.field_policy).cmp(&(other.access_type, other.field_policy))
        })
    }
}
impl fmt::Debug for CheckRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.key().fmt(f)
    }
}

/// A check that is decided without looking at data. Wrap it with [`simple_check`].
///
/// ```
/// use ash::policy::{PolicyState, SimpleCheck};
/// use ash::prelude::*;
///
/// struct ChangingNothingExcept(Vec<Atom>);
/// impl SimpleCheck for ChangingNothingExcept {
///     fn opts(&self) -> Keyword {
///         kw! { attributes: Value::list(self.0.clone()) }
///     }
///     fn describe(&self) -> String {
///         format!("changing nothing except {:?}", self.0)
///     }
///     fn matches(&self, _actor: &Value, state: &PolicyState) -> Result<bool> {
///         Ok(state.changeset().is_none_or(|c| c.attributes.keys().all(|a| self.0.contains(a))))
///     }
/// }
///
/// resource! {
///     pub Post, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
///     policies {
///         policy action_type(:update) { authorize_if (ChangingNothingExcept(vec![atom!("title")])) }
///     }
///     // ..
/// #   attributes {
/// #       uuid_primary_key :id
/// #       attribute :title, :string, public?: true
/// #       attribute :state, :string, public?: true
/// #   }
/// #   actions { defaults [update: :*] }
/// }
/// # domain! { pub Blog; resources { resource Post } }
///
/// # fn main() -> ash::Result<()> {
/// let post = Record::new(Post);
/// let update = |input: Map| Changeset::for_update(&post, "update", input, ());
/// assert!(ash::can(update(map! { title: "x" }), Value::Nil, ())?);
/// assert!(!ash::can(update(map! { state: "x" }), Value::Nil, ())?);
/// # Ok(())
/// # }
/// ```
#[allow(unused_variables)]
pub trait SimpleCheck: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    /// The options. They must tell apart checks that can give different answers.
    fn opts(&self) -> Keyword {
        Keyword::new()
    }
    fn init(&self) -> Result<()> {
        Ok(())
    }
    fn describe(&self) -> String;
    /// Whether the request matches.
    fn matches(&self, actor: &Value, state: &PolicyState) -> Result<bool>;
    fn requires_original_data(&self, state: &PolicyState) -> bool {
        false
    }
    /// See [`Check::simplify`].
    fn simplify(&self, this: &CheckRef, resource: Resource) -> Expression<CheckRef> {
        Expression::Variable(this.clone())
    }
    /// See [`Check::implies`].
    fn implies(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        this == other
    }
    /// See [`Check::conflicts`].
    fn conflicts(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        false
    }
}
struct SimpleCheckAdapter<T>(T);
impl<T: SimpleCheck> Check for SimpleCheckAdapter<T> {
    fn name(&self) -> Atom {
        self.0.name()
    }
    fn opts(&self) -> Keyword {
        self.0.opts()
    }
    fn init(&self) -> Result<()> {
        self.0.init()
    }
    fn check_type(&self) -> CheckType {
        CheckType::Simple
    }
    fn describe(&self) -> String {
        self.0.describe()
    }
    fn strict_check(&self, actor: &Value, state: &PolicyState) -> Result<CheckOutcome> {
        self.0.matches(actor, state).map(Into::into)
    }
    fn requires_original_data(&self, state: &PolicyState) -> bool {
        self.0.requires_original_data(state)
    }
    fn simplify(&self, this: &CheckRef, resource: Resource) -> Expression<CheckRef> {
        self.0.simplify(this, resource)
    }
    fn implies(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        self.0.implies(this, other, resource)
    }
    fn conflicts(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        self.0.conflicts(this, other, resource)
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
}
/// Makes a check out of a [`SimpleCheck`].
pub fn simple_check(check: impl SimpleCheck) -> CheckRef {
    CheckRef::new(SimpleCheckAdapter(check))
}

/// A check expressed as a filter. Wrap it with [`filter_check`].
#[allow(unused_variables)]
pub trait FilterCheck: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    /// The options. They must tell apart checks that can give different answers.
    fn opts(&self) -> Keyword {
        Keyword::new()
    }
    fn init(&self) -> Result<()> {
        Ok(())
    }
    /// Defaults to the name of the check. Breakdowns show the filter as well.
    fn describe(&self) -> Option<String> {
        None
    }
    /// The records for which the check passes. May contain templates.
    fn filter(&self, actor: &Value, state: &PolicyState) -> Result<Expr>;
    /// The records for which the check does not pass. Defaults to the negation of the filter.
    ///
    /// Related data that does not exist makes a filter `nil`, and so its negation too. Customize
    /// this to `not(owner.id == 1) or is_nil(owner.id)`, for example, to match those records.
    fn reject(&self, actor: &Value, state: &PolicyState) -> Result<Option<Expr>> {
        Ok(None)
    }
    fn requires_original_data(&self, state: &PolicyState) -> bool {
        false
    }
    fn prefer_expanded_description(&self) -> bool {
        false
    }
    /// See [`Check::simplify`].
    fn simplify(&self, this: &CheckRef, resource: Resource) -> Expression<CheckRef> {
        Expression::Variable(this.clone())
    }
    /// See [`Check::implies`].
    fn implies(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        this == other
    }
    /// See [`Check::conflicts`].
    fn conflicts(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        false
    }
}
/// Makes a check out of a [`FilterCheck`].
pub fn filter_check(check: impl FilterCheck) -> CheckRef {
    CheckRef::new(super::filter_check::FilterCheckAdapter(check))
}
