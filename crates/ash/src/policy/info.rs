//! Policy introspection (`Ash.Policy.Info`).

use super::authorizer::PolicyAuthorizer;
use super::checks::always;
use super::formula::PolicySet;
use super::{
    AccessType, CheckRef, Effect, FieldPolicy, FieldSelection, PoliciesDsl, Policy, PolicyCheck,
    PolicyEntry, PolicyGroup, PrivateFields,
};
use crate::authorizer::{Authorizer, AuthorizerContext, StrictCheckResult};
use crate::error::ErrorClass;
use crate::{Action, AshError, Atom, Domain, Resource, Result, Subject, Value};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

// ------------------------------------------------------------------------------------ Resolving

/// How the checks of a policy are used, which depends on the policy.
#[derive(Clone, Copy)]
struct Usage {
    access_type: AccessType,
    field_policy: bool,
}
const FIELD_POLICY: Usage = Usage { access_type: AccessType::Filter, field_policy: true };
impl Usage {
    fn apply(self, check: &CheckRef) -> CheckRef {
        CheckRef {
            access_type: check.access_type.or(Some(self.access_type)),
            field_policy: self.field_policy,
            ..check.clone()
        }
    }
    fn condition(self, condition: &[CheckRef]) -> Vec<CheckRef> {
        if condition.is_empty() {
            return vec![self.apply(&always())];
        }
        condition.iter().map(|check| self.apply(check)).collect()
    }
    fn checks(self, checks: &[PolicyCheck]) -> Vec<PolicyCheck> {
        checks.iter().map(|c| PolicyCheck { check: self.apply(&c.check), ..c.clone() }).collect()
    }
}

impl PoliciesDsl {
    /// The policies, without groups, and with the default access type applied.
    pub fn resolve(&self) -> Vec<Policy> {
        fn flatten(entries: &[PolicyEntry], outer: &[CheckRef], out: &mut Vec<Policy>) {
            for entry in entries {
                match entry {
                    PolicyEntry::Policy(policy) => {
                        let own = match &policy.condition[..] {
                            [] => &[always()],
                            own => own,
                        };
                        let condition = [outer, own].concat();
                        out.push(Policy { condition, ..policy.clone() });
                    }
                    PolicyEntry::Group(PolicyGroup { condition, entries }) => {
                        flatten(entries, &[outer, condition].concat(), out)
                    }
                }
            }
        }
        let mut policies = vec![];
        flatten(&self.entries, &[], &mut policies);
        for policy in &mut policies {
            let access_type = policy.access_type.unwrap_or(self.default_access_type);
            let usage = Usage { access_type, field_policy: false };
            policy.access_type = Some(access_type);
            policy.condition = policy.condition.iter().map(|check| usage.apply(check)).collect();
            policy.checks = usage.checks(&policy.checks);
        }
        policies
    }

    /// Problems of the definition, with the section and kind of entity they are in.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = vec![];
        for entry in &self.entries {
            entry_problems(entry, false, &mut problems);
        }
        for policy in &self.field_policies {
            let path: &[&str] = if policy.bypass {
                &["field_policies", "field_policy_bypass"]
            } else {
                &["field_policies", "field_policy"]
            };
            if policy.checks.is_empty() {
                let message = "Field policies must have at least one check.".to_owned();
                problems.push((path, message));
            }
            check_problems(path, &policy.condition, &policy.checks, &mut problems);
        }
        problems
    }
}
/// Where a problem is, and what it is.
type Problem = (&'static [&'static str], String);

fn entry_problems(entry: &PolicyEntry, grouped: bool, out: &mut Vec<Problem>) {
    const GROUP: &[&str] = &["policies", "policy_group"];
    let path: &[&str] = match entry {
        PolicyEntry::Policy(policy) if policy.bypass => &["policies", "bypass"],
        PolicyEntry::Policy(_) => &["policies", "policy"],
        PolicyEntry::Group(_) => GROUP,
    };
    let problem = |message: &str| (path, message.to_owned());
    match entry {
        PolicyEntry::Policy(policy) => {
            let only_forbids =
                |c: &PolicyCheck| matches!(c.effect, Effect::ForbidIf | Effect::ForbidUnless);
            if policy.checks.is_empty() {
                out.push(problem("Policies must have at least one check."));
            } else if policy.bypass && policy.checks.iter().all(only_forbids) {
                out.push(problem(
                    "Bypass policies that can only ever forbid have no effect.\n\n\
                     When a bypass is authorized, it skips all remaining policies (including other \
                     bypasses)\nand authorizes the request. If it fails, it is ignored and the \
                     remaining policies are checked.\n\n\
                     This policy only contains `forbid_if` or `forbid_unless` check types \
                     therefore, it can\nnever have an effect.\n",
                ));
            }
            if grouped && policy.bypass {
                out.push((GROUP, "Policy groups cannot contain bypass policies.".into()));
            }
            check_problems(path, &policy.condition, &policy.checks, out);
        }
        PolicyEntry::Group(group) => {
            if group.entries.is_empty() {
                out.push(problem("Policy groups must contain at least one policy."));
            }
            check_problems(path, &group.condition, &[], out);
            group.entries.iter().for_each(|entry| entry_problems(entry, true, out));
        }
    }
}
fn check_problems(
    path: &'static [&'static str],
    condition: &[CheckRef],
    checks: &[PolicyCheck],
    out: &mut Vec<Problem>,
) {
    for check in condition.iter().chain(checks.iter().map(|c| &c.check)) {
        if let Err(error) = check.init() {
            let message = error.message_text();
            out.push((path, format!("invalid options for `{}`: {message}", check.name())));
        }
    }
}

// -------------------------------------------------------------------------------------- Caching

/// Definitions live forever, so their address identifies them, also when another one with the
/// same name replaces them.
type DefinitionId = usize;
fn resource_id(resource: Resource) -> DefinitionId {
    std::ptr::from_ref(resource.def()) as DefinitionId
}
fn domain_id(domain: Option<Domain>) -> DefinitionId {
    domain.map_or(0, |domain| std::ptr::from_ref(domain.def()) as DefinitionId)
}
type Cache<K, V> = LazyLock<RwLock<HashMap<K, Arc<V>>>>;
fn cached<K: std::hash::Hash + Eq, V>(
    cache: &Cache<K, V>,
    key: K,
    build: impl FnOnce() -> V,
) -> Arc<V> {
    if let Some(found) = cache.read().get(&key) {
        return found.clone();
    }
    // Built without holding the lock, because checks can refer to other resources.
    let built = Arc::new(build());
    cache.write().entry(key).or_insert(built).clone()
}

static POLICIES: Cache<(DefinitionId, DefinitionId, Atom), PolicySet> =
    LazyLock::new(Default::default);
static FIELD_POLICIES: Cache<DefinitionId, FieldPolicies> = LazyLock::new(Default::default);

/// The policies for an action, with their formula.
pub(super) fn policies_for_action(
    domain: Option<Domain>,
    resource: Resource,
    action: &Action,
) -> Arc<PolicySet> {
    let build = || {
        let of_domain = domain.map(|domain| domain.dsl.policies.resolve()).unwrap_or_default();
        PolicySet::with_domain(of_domain, resource.dsl.policies.resolve(), resource, Some(action))
    };
    let is_own_action =
        resource.action(action.name).is_some_and(|own| std::ptr::eq(&**own, action));
    if is_own_action {
        cached(&POLICIES, (domain_id(domain), resource_id(resource), action.name), build)
    } else {
        Arc::new(build())
    }
}

struct FieldPolicies {
    policies: Vec<FieldPolicy>,
    by_field: HashMap<Atom, Arc<PolicySet>>,
}
fn field_policy_index(resource: Resource) -> Arc<FieldPolicies> {
    cached(&FIELD_POLICIES, resource_id(resource), || {
        let policies = resource.dsl.policies.field_policies.clone();
        let covers = |policy: &FieldPolicy, field: Atom| match &policy.fields {
            FieldSelection::All => true,
            FieldSelection::Fields(fields) => fields.contains(&field),
            FieldSelection::AllExcept(except) => !except.contains(&field),
        };
        // Fields with the same policies share them, so that they are only checked once.
        let mut sets: HashMap<Vec<usize>, Arc<PolicySet>> = HashMap::new();
        let mut by_field = HashMap::new();
        for field in resource.fields() {
            let field = field.name();
            let relevant: Vec<usize> = (policies.iter().enumerate())
                .filter(|(_, policy)| covers(policy, field))
                .map(|(index, _)| index)
                .collect();
            if relevant.is_empty() || resource.relationship(field).is_some() {
                continue;
            }
            let set = sets.entry(relevant).or_insert_with_key(|relevant| {
                let policies = relevant.iter().map(|i| field_policy_as_policy(&policies[*i]));
                Arc::new(PolicySet::for_fields(policies.collect(), resource))
            });
            by_field.insert(field, set.clone());
        }
        FieldPolicies { policies, by_field }
    })
}
fn field_policy_as_policy(policy: &FieldPolicy) -> Policy {
    Policy {
        condition: FIELD_POLICY.condition(&policy.condition),
        checks: FIELD_POLICY.checks(&policy.checks),
        bypass: policy.bypass,
        description: policy.description.clone(),
        access_type: Some(AccessType::Filter),
        error_message: None,
        location: None,
    }
}

// -------------------------------------------------------------------------------- Introspection

/// The policies that apply to a resource: the ones of the domain come first.
pub fn policies(domain: Option<Domain>, resource: Resource) -> Vec<Policy> {
    let mut policies = domain.map(|domain| domain.dsl.policies.resolve()).unwrap_or_default();
    policies.extend(resource.dsl.policies.resolve());
    policies
}
pub fn default_access_type(resource: Resource) -> AccessType {
    resource.dsl.policies.default_access_type
}
/// The field policies of a resource. Policies without a condition have the check `always()`.
pub fn field_policies(resource: Resource) -> Vec<FieldPolicy> {
    let with_usage = |policy: &FieldPolicy| FieldPolicy {
        condition: FIELD_POLICY.condition(&policy.condition),
        checks: FIELD_POLICY.checks(&policy.checks),
        ..policy.clone()
    };
    field_policy_index(resource).policies.iter().map(with_usage).collect()
}
pub fn has_field_policies(resource: Resource) -> bool {
    !resource.dsl.policies.field_policies.is_empty()
}
/// Whether the policy authorizer is used by a resource, and has something to say about its fields.
pub fn authorizes_fields(resource: Resource) -> bool {
    has_field_policies(resource) && uses_policies(resource)
}
pub fn uses_policies(resource: Resource) -> bool {
    resource.authorizers().iter().any(|authorizer| authorizer.name() == PolicyAuthorizer.name())
}
/// The field policies that decide about a field. `None` when there are none, which is only
/// possible for the primary key and private fields.
pub fn field_policies_for_field(resource: Resource, field: Atom) -> Option<Arc<PolicySet>> {
    field_policy_index(resource).by_field.get(&field).cloned()
}
/// What happens to private fields that have no field policy.
pub fn private_fields_policy(resource: Resource) -> PrivateFields {
    resource
        .dsl
        .policies
        .private_fields
        .unwrap_or_else(|| crate::config::get().private_fields_policy)
}

/// Whether a query, changeset or action input would pass authorization, as far as that is known
/// without looking at data. `None` when it depends on data.
pub fn strict_check(
    actor: &Value,
    subject: impl Into<Subject>,
    domain: Domain,
) -> Result<Option<bool>> {
    let mut subject = subject.into();
    let private = match &mut subject {
        Subject::Query(query) => &mut query.private,
        Subject::Changeset(changeset) => &mut changeset.private,
        Subject::ActionInput(input) => &mut input.private,
    };
    private.pre_flight_authorization = true;
    let is_query = matches!(subject, Subject::Query(_));
    let (resource, action) = (subject.as_ref().resource(), subject.as_ref().action().cloned());
    let action = action.ok_or_else(|| {
        AshError::framework(
            "Cannot use `strict_check/3` unless an action has been set on the query/changeset",
        )
    })?;
    let state = PolicyAuthorizer.initial_state(actor, resource, &action, Some(domain));
    let context = AuthorizerContext { domain: Some(domain), ..AuthorizerContext::new(subject) };
    Ok(match PolicyAuthorizer.strict_check(state, &context) {
        StrictCheckResult::Error(error) if error.class() == ErrorClass::Framework => {
            return Err(error);
        }
        StrictCheckResult::Error(_) => Some(false),
        StrictCheckResult::Authorized(_) => Some(true),
        StrictCheckResult::Filter(..) | StrictCheckResult::FilterAndCheck(..) if is_query => {
            Some(true)
        }
        _ => None,
    })
}

/// Explains the policies of a resource in words.
pub fn describe_resource(domain: Option<Domain>, resource: Resource) -> String {
    let indent = |text: &str| {
        text.split('\n').map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n")
    };
    let describe = |policy: &Policy| {
        let conditions: Vec<String> = policy.condition.iter().map(|c| c.describe()).collect();
        let checks: Vec<String> = policy
            .checks
            .iter()
            .map(|c| format!("{}: {}", c.effect.as_str(), c.check.describe()))
            .collect();
        format!(
            "When:\n{}\nThen:\n{}",
            indent(&conditions.join(" and ")),
            indent(&format!("{}\n", checks.join("\n")))
        )
    };
    policies(domain, resource).iter().map(describe).collect::<Vec<_>>().join("\n")
}
