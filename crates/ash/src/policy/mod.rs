//! Policies: declarative authorization.
//!
//! A policy has a condition and a list of checks that authorize or forbid. All policies whose
//! condition applies must pass; a bypass that passes makes the ones after it irrelevant. The
//! authorizer turns everything into a boolean formula, and solves it with as few checks as
//! possible. Checks that depend on data become filters when possible.

pub mod authorizer;
pub mod chart;
pub mod check;
pub mod checks;
mod filter_check;
pub mod formula;
pub mod info;
pub mod report;

pub use authorizer::{PolicyAuthorizer, PolicyState};
pub use check::{
    Check, CheckKey, CheckOutcome, CheckRef, CheckType, FilterCheck, SimpleCheck, filter_check,
    simple_check,
};
pub use formula::{Decision, Facts, PolicySet, Scenario};
pub use report::PolicyBreakdown;

use crate::resource::{ResourceDsl, ResourceEntity};
use crate::{Action, AshError, Atom, Domain, Location, Resource, Subject, Value};
use std::sync::Arc;

/// What a check does when it passes or fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    AuthorizeIf,
    AuthorizeUnless,
    ForbidIf,
    ForbidUnless,
}
impl Effect {
    pub fn as_str(&self) -> &'static str {
        match self {
            Effect::AuthorizeIf => "authorize_if",
            Effect::AuthorizeUnless => "authorize_unless",
            Effect::ForbidIf => "forbid_if",
            Effect::ForbidUnless => "forbid_unless",
        }
    }
}
/// `authorize_if check` and friends.
#[derive(Clone, Debug, PartialEq)]
pub struct PolicyCheck {
    pub effect: Effect,
    pub check: CheckRef,
    /// Replaces the description of the check when results are explained.
    pub name: Option<String>,
}
impl PolicyCheck {
    pub fn new(effect: Effect, check: impl Into<CheckRef>) -> Self {
        PolicyCheck { effect, check: check.into(), name: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AccessType {
    /// Everything must be decided before data is loaded.
    Strict,
    /// Checks become filters; the rest must be decided before data is loaded.
    ///
    /// Checks of type [`CheckType::Manual`] that can not decide without data are not filters. They
    /// are run on the records that the filters allow, and on the ones that are written. A read does
    /// not return anything because of such a check alone: that would mean to look at every record
    /// there is, which policies with [`AccessType::Runtime`] do.
    #[default]
    Filter,
    /// Like filter, but checks can also run on the loaded data.
    Runtime,
}

/// The data given to a function that makes the error of a policy.
#[derive(Clone, Debug)]
pub struct ErrorMessageContext {
    pub resource: Resource,
    pub action: Option<Arc<Action>>,
    pub actor: Option<Value>,
    pub domain: Option<Domain>,
    pub tenant: Option<Value>,
}
/// A custom error for when a policy is the reason that a request is forbidden.
#[derive(Clone)]
pub enum ErrorMessage {
    /// Replaces the message of the standard error.
    Text(String),
    Function(Arc<dyn Fn(&Subject, &ErrorMessageContext) -> CustomError + Send + Sync>),
}
/// What the function of an [`ErrorMessage`] returns.
#[derive(Clone, Debug)]
pub enum CustomError {
    /// Replaces the message of the standard error.
    Message(String),
    /// Replaces the standard error.
    Error(AshError),
}
impl ErrorMessage {
    /// A function that returns a message, or an error that replaces the standard one.
    pub fn function<R: Into<CustomError>>(
        f: impl Fn(&Subject, &ErrorMessageContext) -> R + Send + Sync + 'static,
    ) -> Self {
        ErrorMessage::Function(Arc::new(move |subject, context| f(subject, context).into()))
    }
}
impl From<&str> for ErrorMessage {
    fn from(text: &str) -> Self {
        ErrorMessage::Text(text.into())
    }
}
impl From<String> for ErrorMessage {
    fn from(text: String) -> Self {
        ErrorMessage::Text(text)
    }
}
impl From<&str> for CustomError {
    fn from(text: &str) -> Self {
        CustomError::Message(text.into())
    }
}
impl From<String> for CustomError {
    fn from(text: String) -> Self {
        CustomError::Message(text)
    }
}
impl From<AshError> for CustomError {
    fn from(error: AshError) -> Self {
        CustomError::Error(error)
    }
}

/// `policy` or `bypass`.
#[derive(Clone)]
pub struct Policy {
    /// All of them must apply. Empty means always.
    pub condition: Vec<CheckRef>,
    pub checks: Vec<PolicyCheck>,
    pub bypass: bool,
    pub description: Option<String>,
    /// Defaults to `default_access_type`.
    pub access_type: Option<AccessType>,
    pub error_message: Option<ErrorMessage>,
    /// Where it was written.
    pub location: Option<Location>,
}
impl Policy {
    pub fn new(condition: Vec<CheckRef>) -> Self {
        Policy {
            condition,
            checks: vec![],
            bypass: false,
            description: None,
            access_type: None,
            error_message: None,
            location: None,
        }
    }
    pub fn bypass(condition: Vec<CheckRef>) -> Self {
        Policy { bypass: true, ..Policy::new(condition) }
    }
    pub fn check(mut self, effect: Effect, check: impl Into<CheckRef>) -> Self {
        self.checks.push(PolicyCheck::new(effect, check));
        self
    }
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    pub fn access_type(mut self, access_type: AccessType) -> Self {
        self.access_type = Some(access_type);
        self
    }
    pub fn error_message(mut self, message: impl Into<ErrorMessage>) -> Self {
        self.error_message = Some(message.into());
        self
    }
    pub fn authorize_if(self, check: impl Into<CheckRef>) -> Self {
        self.check(Effect::AuthorizeIf, check)
    }
    pub fn authorize_unless(self, check: impl Into<CheckRef>) -> Self {
        self.check(Effect::AuthorizeUnless, check)
    }
    pub fn forbid_if(self, check: impl Into<CheckRef>) -> Self {
        self.check(Effect::ForbidIf, check)
    }
    pub fn forbid_unless(self, check: impl Into<CheckRef>) -> Self {
        self.check(Effect::ForbidUnless, check)
    }
}
impl PartialEq for Policy {
    fn eq(&self, other: &Self) -> bool {
        self.condition == other.condition
            && self.checks == other.checks
            && self.bypass == other.bypass
            && self.description == other.description
            && self.access_type == other.access_type
    }
}
impl std::fmt::Debug for Policy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct(if self.bypass { "Bypass" } else { "Policy" })
            .field("condition", &self.condition)
            .field("checks", &self.checks)
            .field("description", &self.description)
            .finish()
    }
}

/// `policy_group condition { .. }`. Flattened: the condition is added to every policy inside.
#[derive(Clone, Debug)]
pub struct PolicyGroup {
    pub condition: Vec<CheckRef>,
    pub entries: Vec<PolicyEntry>,
}
#[derive(Clone, Debug)]
pub enum PolicyEntry {
    Policy(Policy),
    Group(PolicyGroup),
}

/// The fields a field policy covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldSelection {
    /// `:*`: every field that no other field policy names.
    All,
    Fields(Vec<Atom>),
    /// `[:*, except: ..]`-style selections.
    AllExcept(Vec<Atom>),
}
/// `field_policy` or `field_policy_bypass`.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldPolicy {
    pub fields: FieldSelection,
    pub condition: Vec<CheckRef>,
    pub checks: Vec<PolicyCheck>,
    pub bypass: bool,
    pub description: Option<String>,
}
impl FieldPolicy {
    /// `field_policy fields, condition`
    pub fn new(fields: impl Into<FieldSelection>, condition: Vec<CheckRef>) -> Self {
        FieldPolicy {
            fields: fields.into(),
            condition,
            checks: vec![],
            bypass: false,
            description: None,
        }
    }
    /// `field_policy_bypass fields, condition`
    pub fn bypass(fields: impl Into<FieldSelection>, condition: Vec<CheckRef>) -> Self {
        FieldPolicy { bypass: true, ..FieldPolicy::new(fields, condition) }
    }
    pub fn check(mut self, effect: Effect, check: impl Into<CheckRef>) -> Self {
        self.checks.push(PolicyCheck::new(effect, check));
        self
    }
    pub fn authorize_if(self, check: impl Into<CheckRef>) -> Self {
        self.check(Effect::AuthorizeIf, check)
    }
    pub fn authorize_unless(self, check: impl Into<CheckRef>) -> Self {
        self.check(Effect::AuthorizeUnless, check)
    }
    pub fn forbid_if(self, check: impl Into<CheckRef>) -> Self {
        self.check(Effect::ForbidIf, check)
    }
    pub fn forbid_unless(self, check: impl Into<CheckRef>) -> Self {
        self.check(Effect::ForbidUnless, check)
    }
}
impl From<&[&str]> for FieldSelection {
    fn from(names: &[&str]) -> Self {
        match names {
            ["*"] => FieldSelection::All,
            names => FieldSelection::Fields(names.iter().map(|n| Atom::new(n)).collect()),
        }
    }
}
impl<const N: usize> From<[&str; N]> for FieldSelection {
    fn from(names: [&str; N]) -> Self {
        FieldSelection::from(&names[..])
    }
}
impl From<&str> for FieldSelection {
    fn from(name: &str) -> Self {
        FieldSelection::from([name])
    }
}
/// What happens to private fields that have no field policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrivateFields {
    #[default]
    Show,
    Hide,
    /// They must be covered by field policies.
    Include,
}

/// The `policies` and `field_policies` sections.
#[derive(Clone, Debug)]
pub struct PoliciesDsl {
    pub default_access_type: AccessType,
    pub entries: Vec<PolicyEntry>,
    pub field_policies: Vec<FieldPolicy>,
    /// Defaults to the configuration.
    pub private_fields: Option<PrivateFields>,
}
impl Default for PoliciesDsl {
    fn default() -> Self {
        PoliciesDsl {
            default_access_type: AccessType::Filter,
            entries: vec![],
            field_policies: vec![],
            private_fields: None,
        }
    }
}
impl From<Policy> for PolicyEntry {
    fn from(value: Policy) -> Self {
        PolicyEntry::Policy(value)
    }
}
impl From<PolicyGroup> for PolicyEntry {
    fn from(value: PolicyGroup) -> Self {
        PolicyEntry::Group(value)
    }
}
/// Policies can be added to a resource with [`ResourceDsl::add`].
impl ResourceEntity for Policy {
    fn add_to(self, dsl: &mut ResourceDsl) {
        dsl.policies.entries.push(self.into());
    }
}
impl ResourceEntity for PolicyGroup {
    fn add_to(self, dsl: &mut ResourceDsl) {
        dsl.policies.entries.push(self.into());
    }
}
impl ResourceEntity for FieldPolicy {
    fn add_to(self, dsl: &mut ResourceDsl) {
        dsl.policies.field_policies.push(self);
    }
}
