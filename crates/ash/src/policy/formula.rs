//! Translation of policies into boolean formulas, and solving them.
//!
//! The formula of a list of policies says: at least one policy applies, and every policy that
//! applies passes, unless a bypass before it passes. Everything that is known without data is
//! filled in first, from left to right, and nothing is checked that does not matter. The solver
//! then finds the ways, the *scenarios*, in which the remaining checks can satisfy the formula.

use super::authorizer::PolicyState;
use super::check::{CheckKey, CheckRef};
use super::checks::{self, ActorAbsent, Static};
use super::{Effect, Policy, PolicyCheck};
use crate::changeset::ChangesetData;
use crate::{Action, AshError, ErrorKind, Resource, Result};
use ash_sat::{Expression, Formula, ScenarioOptions};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{Hash, Hasher};

/// Checks with the outcome they need for a request to be authorized.
pub type Scenario = Vec<(CheckRef, bool)>;

// --------------------------------------------------------------------------------------- Facts

/// A check without regard to how a policy uses it.
#[derive(Clone)]
pub(crate) struct FactKey(CheckRef);
impl PartialEq for FactKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.key() == other.0.key()
    }
}
impl Eq for FactKey {}
impl Hash for FactKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.key().hash(state)
    }
}
impl FactKey {
    pub fn new(check: &CheckRef) -> Self {
        FactKey(check.clone())
    }
}

/// The outcomes of the checks that ran.
#[derive(Clone, Default)]
pub struct Facts(HashMap<FactKey, Option<bool>>);
impl Facts {
    /// Whether the check passed. `None` when it did not run, or could not be decided.
    pub fn get(&self, check: &CheckRef) -> Option<bool> {
        if let Some(fixed) = check.downcast::<Static>() {
            return Some(fixed.result);
        }
        let known = self.outcome(check).flatten();
        if known.is_none() && check.downcast::<ActorAbsent>().is_some() {
            // It is solved as the opposite of `actor_present`.
            return self.outcome(&checks::actor_present()).flatten().map(|present| !present);
        }
        known
    }
    /// The recorded outcome: `Some(None)` when the check ran, but could not be decided.
    pub fn outcome(&self, check: &CheckRef) -> Option<Option<bool>> {
        self.0.get(&FactKey::new(check)).copied()
    }
    pub fn insert(&mut self, check: &CheckRef, outcome: Option<bool>) {
        self.0.insert(FactKey::new(check), outcome);
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&CheckKey, Option<bool>)> {
        self.0.iter().map(|(key, outcome)| (key.0.key(), *outcome))
    }
}
impl fmt::Debug for Facts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

// ------------------------------------------------------------------------------------- Formulas

/// Policies that are solved together, with the formula they translate to.
#[derive(Clone, Debug)]
pub struct PolicySet {
    policies: Vec<Policy>,
    /// Simplified as far as possible without a request.
    expression: Expression<CheckRef>,
    /// The checks that only depend on the action. They are decided in the expression already.
    action_checks: Vec<(CheckRef, bool)>,
    for_fields: bool,
}
impl PolicySet {
    /// The policies for a resource. With an action, everything that depends on it is decided.
    pub fn new(policies: Vec<Policy>, resource: Resource, action: Option<&Action>) -> Self {
        PolicySet::with_domain(vec![], policies, resource, action)
    }
    /// The policies of a domain, followed by the ones of a resource.
    pub(super) fn with_domain(
        domain: Vec<Policy>,
        own: Vec<Policy>,
        resource: Resource,
        action: Option<&Action>,
    ) -> Self {
        let decide =
            |check: &CheckRef| action.and_then(|action| checks::decide_for_action(check, action));
        // Both parts are simplified on their own first, and the policies of the domain without
        // regard to the action. This decides what the formula looks like in breakdowns.
        let statically = |expression: Expression<CheckRef>| {
            let simplify = &mut |check: &CheckRef| match decide(check) {
                Some(result) => Expression::Const(result),
                None if checks::has_fixed_simplification(check) => check.simplify(check, resource),
                None => Expression::Variable(check.clone()),
            };
            expression.expand(simplify).simplify()
        };
        let (applies, passes) = fold(&own, Expression::FALSE, Expression::TRUE, &|check| check);
        let (applies, passes) = (statically(applies), statically(passes));
        let expression = if domain.is_empty() {
            let is_decided = applies.as_bool().is_some();
            let closed = close(applies, passes);
            if is_decided { closed } else { closed.simplify() }
        } else {
            let rest = |part| Expression::Variable(part);
            let (one, all) =
                fold(&domain, rest(Part::RestApplies), rest(Part::RestPasses), &Part::Check);
            let simplify = &mut |part: &Part| match part {
                Part::Check(check) if checks::has_fixed_simplification(check) => {
                    check.simplify(check, resource).map(&mut |check| Part::Check(check.clone()))
                }
                part => Expression::Variable(part.clone()),
            };
            let template = close(one, all).expand(simplify).simplify();
            let compose = &mut |part: &Part| match part {
                Part::RestApplies => applies.clone(),
                Part::RestPasses => passes.clone(),
                Part::Check(check) => match decide(check) {
                    Some(result) => Expression::Const(result),
                    None => Expression::Variable(check.clone()),
                },
            };
            template.expand(compose).fold_constants()
        };
        let expression = expression.expand(&mut |check| simplify_check(check, resource));

        let policies = [domain, own].concat();
        let mut action_checks: Vec<(CheckRef, bool)> = vec![];
        for policy in &policies {
            for check in policy.condition.iter().chain(policy.checks.iter().map(|c| &c.check)) {
                if let Some(result) = decide(check)
                    && !action_checks.iter().any(|(other, _)| other.key() == check.key())
                {
                    action_checks.push((check.clone(), result));
                }
            }
        }
        PolicySet { policies, expression, action_checks, for_fields: false }
    }
    pub(super) fn for_fields(policies: Vec<Policy>, resource: Resource) -> Self {
        PolicySet { for_fields: true, ..PolicySet::new(policies, resource, None) }
    }
    pub fn policies(&self) -> &[Policy] {
        &self.policies
    }
    /// The formula that has to be satisfied.
    pub fn expression(&self) -> &Expression<CheckRef> {
        &self.expression
    }
    /// The policy that is the reason for a request being forbidden: the first one that forbids it,
    /// or else the first one that does not authorize it.
    pub fn responsible_for_forbidden(&self, facts: &Facts) -> Option<(&Policy, Decision)> {
        if self.for_fields {
            return None;
        }
        let relevant = self
            .policies
            .iter()
            .filter(|policy| !policy.bypass && policy.may_apply(facts))
            .map(|policy| (policy, policy.evaluate(facts)));
        let mut unknown = None;
        for (policy, decision) in relevant {
            match decision {
                Decision::Forbidden => return Some((policy, decision)),
                Decision::Unknown => unknown = unknown.or(Some((policy, decision))),
                Decision::Authorized => {}
            }
        }
        unknown
    }
}
impl std::ops::Deref for PolicySet {
    type Target = [Policy];
    fn deref(&self) -> &[Policy] {
        &self.policies
    }
}

/// A variable in the formula of the policies of a domain.
#[derive(Clone, PartialEq)]
enum Part {
    Check(CheckRef),
    /// What the policies of the resource contribute.
    RestApplies,
    RestPasses,
}

/// Folds the policies from right to left into "at least one of them applies", and "all that apply
/// pass".
fn fold<V>(
    policies: &[Policy],
    applies: Expression<V>,
    passes: Expression<V>,
    variable: &dyn Fn(CheckRef) -> V,
) -> (Expression<V>, Expression<V>) {
    policies.iter().rfold((applies, passes), |(one_applies, all_pass), policy| {
        let expression = |e: Expression<CheckRef>| e.map(&mut |check| variable(check.clone()));
        let condition = || expression(policy.condition_expression());
        let passes = || condition().and(expression(policy.checks_expression()));
        if policy.bypass {
            // A bypass only applies when it authorizes.
            (passes().or(one_applies), passes().or(all_pass))
        } else {
            (condition().or(one_applies), passes().implied_by(condition()).and(all_pass))
        }
    })
}
fn close<V>(one_applies: Expression<V>, all_pass: Expression<V>) -> Expression<V> {
    match (one_applies.as_bool(), all_pass.as_bool()) {
        (Some(false), _) => Expression::FALSE,
        (Some(true), _) => all_pass,
        (_, Some(true)) => one_applies,
        _ => one_applies.and(all_pass),
    }
}

/// Lets checks rewrite themselves, until none of them changes any more.
fn simplify_check(check: &CheckRef, resource: Resource) -> Expression<CheckRef> {
    match check.simplify(check, resource) {
        Expression::Variable(same) if same == *check => Expression::Variable(same),
        other => other.expand(&mut |inner| {
            if inner == check {
                Expression::Variable(inner.clone())
            } else {
                simplify_check(inner, resource)
            }
        }),
    }
}

/// What the checks of a policy say about a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Authorized,
    Forbidden,
    /// No check decided. The request is forbidden when nothing else is known.
    Unknown,
}

impl Effect {
    /// What the outcome of a check decides.
    pub fn decide(self, outcome: Option<bool>) -> Decision {
        match (self, outcome) {
            (Effect::AuthorizeIf, Some(true)) | (Effect::AuthorizeUnless, Some(false)) => {
                Decision::Authorized
            }
            (Effect::ForbidIf, Some(true)) | (Effect::ForbidUnless, Some(false)) => {
                Decision::Forbidden
            }
            _ => Decision::Unknown,
        }
    }
}

impl Policy {
    fn condition_expression(&self) -> Expression<CheckRef> {
        Expression::all(self.condition.iter().cloned().map(Expression::Variable))
    }
    fn checks_expression(&self) -> Expression<CheckRef> {
        self.checks.iter().rfold(Expression::FALSE, |rest, PolicyCheck { effect, check, .. }| {
            let check = Expression::Variable(check.clone());
            match effect {
                Effect::AuthorizeIf => check.or(rest),
                Effect::AuthorizeUnless => check.implies(rest),
                Effect::ForbidIf => check.not().and(rest),
                Effect::ForbidUnless => check.and(rest),
            }
        })
    }
    /// What the checks of the policy decide, from what is known. The first check that decides
    /// something wins. No check is run.
    pub fn evaluate(&self, facts: &Facts) -> Decision {
        self.checks
            .iter()
            .map(|check| check.effect.decide(facts.get(&check.check)))
            .find(|decision| *decision != Decision::Unknown)
            .unwrap_or(Decision::Unknown)
    }
    /// Whether no part of the condition is known to be false.
    pub fn may_apply(&self, facts: &Facts) -> bool {
        self.condition.iter().all(|check| facts.get(check) != Some(false))
    }
}

/// Writes a formula with the descriptions of its checks.
pub fn debug_expression(expression: &Expression<CheckRef>, label: &str) -> String {
    format!("{label}:\n\n{}", expression.render(&|check| format!("{:?}", check.describe())))
}

// -------------------------------------------------------------------------------------- Solving

/// How the policies of a request can be satisfied.
#[derive(Clone, Debug, PartialEq)]
pub enum Solution {
    Decided(bool),
    /// Every way to authorize the request. Any one of them is enough. Never empty.
    Scenarios(Vec<Scenario>),
}

impl PolicyState {
    /// Runs the strict checks that matter, and finds the ways to satisfy the policies.
    pub fn solve(&mut self) -> Result<Solution> {
        let policies = self.policies.clone();
        for (check, result) in &policies.action_checks {
            self.facts.insert(check, Some(*result));
        }
        let mut expression = self.fold_constants(policies.expression())?;
        if expression.as_bool().is_none() {
            expression = expand_invariants(expression, self.resource).simplify();
        }
        self.solver_statement = Some(expression.clone());
        if let Some(result) = expression.as_bool() {
            return Ok(Solution::Decided(result));
        }
        let resource = self.resource;
        let options = ScenarioOptions {
            sorter: Some(Box::new(|left: &CheckRef, right: &CheckRef| {
                let key = |check| (checks::priority(check), check);
                key(left).cmp(&key(right))
            })),
            conflicts: Some(Box::new(move |left: &CheckRef, right: &CheckRef| {
                left.conflicts(left, right, resource)
            })),
            implies: Some(Box::new(move |left: &CheckRef, right: &CheckRef| {
                left.implies(left, right, resource)
            })),
        };
        let scenarios = Formula::from_expression(&expression).satisfying_scenarios(&options);
        Ok(if scenarios.is_empty() {
            Solution::Decided(false)
        } else {
            Solution::Scenarios(scenarios)
        })
    }

    /// Replaces checks by their outcome from left to right, without running checks that can not
    /// change the result any more.
    fn fold_constants(
        &mut self,
        expression: &Expression<CheckRef>,
    ) -> Result<Expression<CheckRef>> {
        Ok(match expression {
            Expression::Const(value) => Expression::Const(*value),
            Expression::Variable(check) => match self.decide(check)? {
                Some(value) => Expression::Const(value),
                None => Expression::Variable(check.clone()),
            },
            Expression::Not(inner) => match self.fold_constants(inner)? {
                Expression::Const(value) => Expression::Const(!value),
                inner => inner.not(),
            },
            Expression::And(left, right) => match self.fold_constants(left)? {
                Expression::Const(false) => Expression::FALSE,
                Expression::Const(true) => self.fold_constants(right)?,
                left => match self.fold_constants(right)? {
                    Expression::Const(false) => Expression::FALSE,
                    Expression::Const(true) => left,
                    right => left.and(right),
                },
            },
            Expression::Or(left, right) => match self.fold_constants(left)? {
                Expression::Const(true) => Expression::TRUE,
                Expression::Const(false) => self.fold_constants(right)?,
                left => match self.fold_constants(right)? {
                    Expression::Const(true) => Expression::TRUE,
                    Expression::Const(false) => left,
                    right => left.or(right),
                },
            },
        })
    }

    /// The outcome of a check, from the facts or by running its strict check. `None` when it can
    /// not be decided without data.
    pub fn decide(&mut self, check: &CheckRef) -> Result<Option<bool>> {
        if let Some(fixed) = check.downcast::<Static>() {
            return Ok(Some(fixed.result));
        }
        if let Some(outcome) = self.facts.outcome(check) {
            return Ok(outcome);
        }
        if self.original_data_is_missing() && check.requires_original_data(self) {
            let source = format!("check: {} requires initial data", check.describe());
            return Err(AshError::new(ErrorKind::InitialDataRequired).with("source", source));
        }
        let outcome = check.strict_check(&self.actor, self)?.as_bool();
        self.facts.insert(check, outcome);
        Ok(outcome)
    }
    fn original_data_is_missing(&self) -> bool {
        self.changeset().is_some_and(|c| matches!(c.data, ChangesetData::NotAvailable))
    }
}

/// Adds what is known about how the checks in an expression relate to each other.
fn expand_invariants(expression: Expression<CheckRef>, resource: Resource) -> Expression<CheckRef> {
    let mut variables: Vec<CheckRef> = vec![];
    expression.for_each_variable(&mut |check| variables.push(check.clone()));
    let mut seen = HashSet::new();
    let variables: Vec<CheckRef> =
        variables.into_iter().rev().filter(|check| seen.insert(check.clone())).collect();
    let pairs = variables
        .iter()
        .flat_map(|left| variables.iter().map(move |right| (left, right)))
        .filter(|(left, right)| left != right && left.implies(left, right, resource));
    pairs.fold(expression, |expression, (left, right)| {
        let variable = |check: &CheckRef| Expression::Variable(check.clone());
        expression.and(variable(left).implies(variable(right)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::checks::*;
    use crate::resource::{Attribute, ResourceDsl};
    use std::collections::BTreeSet;

    /// Repeats itself for the same seed.
    struct Random(u64);
    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as usize % limit
        }
        fn pick<T: Clone>(&mut self, from: &[T]) -> T {
            from[self.below(from.len())].clone()
        }
        fn policies(&mut self) -> Vec<Policy> {
            (0..self.below(5)).map(|_| self.policy()).collect()
        }
        fn policy(&mut self) -> Policy {
            let types = |types: &[&str]| action_type(types.iter().map(|t| (*t).into()).collect());
            let names = |names: &[&str]| action(names.iter().map(|n| (*n).into()).collect());
            let flag = |name: &str| actor_attribute_equals(name, true);
            let conditions = [
                types(&["read"]),
                types(&["create", "update"]),
                names(&["special"]),
                names(&["read", "destroy"]),
                private_action(),
                always(),
                never(),
                actor_absent(),
                flag("one"),
                flag("two"),
            ];
            let checks = [
                flag("one"),
                flag("two"),
                flag("three"),
                always(),
                never(),
                types(&["read"]),
                actor_absent(),
            ];
            let effects = [
                Effect::AuthorizeIf,
                Effect::ForbidIf,
                Effect::AuthorizeUnless,
                Effect::ForbidUnless,
            ];
            let condition = (0..self.below(3)).map(|_| self.pick(&conditions)).collect();
            let policy = match self.below(2) {
                0 => Policy::new(condition),
                _ => Policy::bypass(condition),
            };
            (0..1 + self.below(3)).fold(policy, |policy, _| {
                let effect = self.pick(&effects);
                policy.check(effect, self.pick(&checks))
            })
        }
    }

    /// The policies of a domain and of a resource are put together from two formulas. That says
    /// the same as a formula of all policies.
    #[test]
    fn policies_of_a_domain_and_a_resource_are_like_one_list() {
        let resource = ResourceDsl::new("policy.formula.Resource")
            .add(Attribute::uuid_primary_key("id"))
            .add(Action::read("read"))
            .add(Action::read("special"))
            .add(Action::read("internal").tap(|action| action.public = false))
            .add(Action::create("create"))
            .add(Action::update("update"))
            .add(Action::destroy("destroy"))
            .build()
            .unwrap();
        let mut random = Random(0x9e3779b97f4a7c15);
        for _ in 0..500 {
            let (domain, own) = (random.policies(), random.policies());
            for action in resource.actions() {
                let all = PolicySet::new([&domain[..], &own].concat(), resource, Some(action));
                let composed =
                    PolicySet::with_domain(domain.clone(), own.clone(), resource, Some(action));
                let (all, composed) = (all.expression(), composed.expression());
                let mut variables: BTreeSet<&CheckKey> = BTreeSet::new();
                for expression in [all, composed] {
                    expression.for_each_variable(&mut |check| {
                        variables.insert(check.key());
                    });
                }
                for bits in 0..1u32 << variables.len() {
                    let value = |check: &CheckRef| {
                        let index = variables.iter().position(|key| *key == check.key()).unwrap();
                        bits & (1 << index) != 0
                    };
                    let context = || format!("{:?} with {domain:?} and {own:?}", action.name);
                    assert_eq!(all.eval(&value), composed.eval(&value), "{}", context());
                }
            }
        }
    }
}
