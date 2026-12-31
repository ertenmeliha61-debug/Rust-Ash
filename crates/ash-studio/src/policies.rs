//! The policies that decide about an action.

use crate::blueprint::{Check, Failure, Origin, Policy, Step, StepKind};
use crate::phrases::{Filling, Several, Text, all};
use crate::titles::{failure, holds, type_name};
use crate::{phrases, text};
use ash::domain::AuthorizeWhen;
use ash::filter::list_refs;
use ash::policy::checks::{
    AccessingFrom, ActionName, ActionTypeIs, ActorAbsent, ActorPresent, CanRead,
    ChangingAttributes, ChangingRelationships, ExpressionCheck, FilteringOn, Loading,
    PrivateAction, RelatesToActorVia, RelatingToActor, ResourceIs, Selecting, SignalIn, Static,
};
use ash::policy::{self, AccessType, CheckRef, CheckType, Effect, PolicyAuthorizer, PolicyCheck};
use ash::resource::ActionType;
use ash::{Action, Resource, ResourceRef};
use ash_api::Status;

/// What the authorizers of the resource do, in order.
pub(crate) fn steps(resource: Resource, action: &Action) -> Vec<Step> {
    use ash::authorizer::Authorizer;
    let mut steps = vec![];
    for authorizer in resource.authorizers() {
        if authorizer.name() == PolicyAuthorizer.name() {
            steps.extend(policies(resource, action));
            continue;
        }
        let name = type_name(authorizer.name().as_str());
        steps.push(Step {
            origin: Origin::Resource,
            failure: Some(forbidden()),
            ..Step::new(StepKind::Policy, phrases::ASK.with([("name", name.into())]))
        });
    }
    let domain = resource.domain();
    if domain.is_some_and(|domain| domain.authorize() == AuthorizeWhen::WhenRequested) {
        for step in &mut steps {
            step.conditions.insert(0, phrases::ACTOR_OR_ASKED.into());
        }
    }
    steps
}
fn policies(resource: Resource, action: &Action) -> Vec<Step> {
    let of_domain = resource.domain().map(|domain| domain.dsl.policies.resolve());
    let of_domain = of_domain.unwrap_or_default().into_iter().map(|p| (Origin::Domain, p));
    let own = resource.dsl.policies.resolve().into_iter().map(|p| (Origin::Resource, p));
    let mut steps: Vec<Step> = of_domain
        .chain(own)
        .filter_map(|(origin, policy)| step(resource, action, origin, &policy))
        .collect();
    match steps.last_mut() {
        None => steps.push(Step {
            failure: Some(forbidden()),
            ..Step::new(StepKind::Policy, phrases::NO_POLICY)
        }),
        // Without a policy after it, somebody who does not pass has nothing that allows it.
        Some(last) if last.policy.as_ref().is_some_and(|policy| policy.bypass) => {
            last.failure = Some(forbidden());
        }
        Some(_) => {}
    }
    steps
}
fn forbidden() -> Failure {
    failure(Status::Forbidden, "forbidden", "you are not allowed to do that".to_owned())
}
pub(crate) fn unauthenticated() -> Failure {
    failure(Status::Unauthenticated, "unauthenticated", "sign in first".to_owned())
}

/// Whether one check allows it in any case, and none before it can refuse.
fn always_passes(checks: &[PolicyCheck], resource: Resource, action: &Action) -> bool {
    let is_allowing =
        |c: &&PolicyCheck| matches!(c.effect, Effect::AuthorizeIf | Effect::AuthorizeUnless);
    checks.iter().take_while(is_allowing).any(|check| {
        decide(&check.check, resource, action) == Some(check.effect == Effect::AuthorizeIf)
    })
}

/// The result of a check that only looks at which action it is.
fn decide(check: &CheckRef, resource: Resource, action: &Action) -> Option<bool> {
    if let Some(check) = check.downcast::<ActionName>() {
        Some(check.names.contains(&action.name))
    } else if let Some(check) = check.downcast::<ActionTypeIs>() {
        Some(check.types.contains(&action.type_))
    } else if let Some(check) = check.downcast::<ResourceIs>() {
        Some(check.resources.iter().filter_map(ResourceRef::try_get).any(|other| other == resource))
    } else if let Some(check) = check.downcast::<Static>() {
        Some(check.result)
    } else {
        check.downcast::<PrivateAction>().map(|_| !action.public)
    }
}
/// Nothing when the policy can not be about the action.
fn step(
    resource: Resource,
    action: &Action,
    origin: Origin,
    policy: &policy::Policy,
) -> Option<Step> {
    let mut conditions = vec![];
    for check in &policy.condition {
        match decide(check, resource, action) {
            Some(false) => return None,
            Some(true) => {}
            None => conditions.push(condition(check)),
        }
    }
    let checks: Vec<Check> = policy.checks.iter().map(|check| self::check(check, action)).collect();
    // A read without the records that somebody may not see is not refused.
    let only_filters = !checks.is_empty() && checks.iter().all(|check| check.filters);
    let failure = match () {
        () if policy.bypass || only_filters || always_passes(&policy.checks, resource, action) => {
            None
        }
        () if only_asks_for_actor(&policy.checks) => Some(unauthenticated()),
        () => Some(forbidden()),
    };
    let title = policy.description.clone().filter(|text| !text.trim().is_empty());
    let title = title.map_or_else(|| self::title(policy, &conditions), Text::Own);
    Some(Step {
        origin,
        conditions,
        failure,
        source: policy.location.map(Into::into),
        policy: Some(Policy { bypass: policy.bypass, checks }),
        ..Step::new(StepKind::Policy, title)
    })
}
fn check(check: &PolicyCheck, action: &Action) -> Check {
    let is_strict = check.check.access_type == Some(AccessType::Strict);
    // An expression about the actor alone is decided before anything is read.
    let is_about_records = check
        .check
        .downcast::<ExpressionCheck>()
        .is_none_or(|check| !list_refs(&check.expr, false, false).is_empty() || has_exists(check));
    let filters = action.type_ == ActionType::Read
        && !is_strict
        && check.check.check_type() == CheckType::Filter
        && is_about_records;
    let type_name = Some(check.check.name().to_string());
    Check { effect: check.effect.as_str(), text: describe(check), filters, type_name }
}
fn has_exists(check: &ExpressionCheck) -> bool {
    check.expr.any(&mut |expr| matches!(expr, ash::Expr::Exists(_)))
}
fn describe(check: &PolicyCheck) -> Text {
    match &check.name {
        Some(name) => Text::own(name.trim()),
        None => known(&check.check).unwrap_or_else(|| Text::own(check.check.describe().trim())),
    }
}
fn condition(check: &CheckRef) -> Text {
    known(check).unwrap_or_else(|| holds(check.describe()))
}
/// A check of Ash in words. The others are code, or described by the developer.
fn known(check: &CheckRef) -> Option<Text> {
    let path = |names: &[ash::Atom]| -> Filling {
        let names: Vec<String> = names.iter().map(ToString::to_string).collect();
        names.join(".").into()
    };
    let named = |phrase: phrases::Phrase, name: Filling| Some(phrase.with([("name", name)]));
    if let Some(check) = check.downcast::<Static>() {
        Some(if check.result { phrases::ALWAYS } else { phrases::NEVER }.into())
    } else if is_presence(check) {
        Some(phrases::SIGNED_IN.into())
    } else if check.downcast::<ActorAbsent>().is_some() {
        Some(phrases::NOT_SIGNED_IN.into())
    } else if let Some(RelatesToActorVia { relationship_path, field: None }) = check.downcast() {
        named(phrases::IS_ACTOR, path(relationship_path))
    } else if let Some(check) = check.downcast::<RelatingToActor>() {
        named(phrases::BECOMES_ACTOR, path(&[check.relationship]))
    } else if let Some(CanRead { relationship_path, action: None }) = check.downcast() {
        named(phrases::ACTOR_CAN_READ, path(relationship_path))
    } else if let Some(check) = check.downcast::<FilteringOn>() {
        named(phrases::FILTERS_ON, path(&[&check.path[..], &[check.field]].concat()))
    } else if let Some(check) = check.downcast::<Selecting>() {
        named(phrases::IS_SELECTED, path(&[check.attribute]))
    } else if let Some(check) = check.downcast::<Loading>() {
        named(phrases::IS_LOADED, path(&[check.field]))
    } else if let Some(check) = check.downcast::<ChangingRelationships>() {
        named(phrases::CHANGES, phrases::any(&check.relationships))
    } else if let Some(check) = check.downcast::<ChangingAttributes>() {
        // What it changes from and to is easier to read as code.
        let is_plain = check
            .changing
            .iter()
            .all(|(_, opts)| opts.as_keyword().is_none_or(|opts| opts.is_empty()));
        let names = check.changing.iter().map(|(name, _)| name);
        is_plain.then(|| phrases::CHANGES.with([("name", all(names))]))
    } else if let Some(check) = check.downcast::<AccessingFrom>() {
        let source = check.source.get().name();
        let name = format!("{}.{}", text::last_segment(source.as_str()), check.relationship);
        named(phrases::COMES_FROM, name.into())
    } else {
        let check = check.downcast::<SignalIn>()?;
        named(phrases::SIGNAL_RUNS_IT, check.signal.to_string().into())
    }
}
fn is_presence(check: &CheckRef) -> bool {
    check.downcast::<ActorPresent>().is_some()
}
/// Whether everybody who is signed in passes.
fn only_asks_for_actor(checks: &[PolicyCheck]) -> bool {
    let asks = |check: &PolicyCheck| match check.effect {
        Effect::AuthorizeIf | Effect::ForbidUnless => is_presence(&check.check),
        Effect::ForbidIf | Effect::AuthorizeUnless => {
            check.check.downcast::<ActorAbsent>().is_some()
        }
    };
    let always = |check: &PolicyCheck| {
        check.effect == Effect::AuthorizeIf
            && check.check.downcast::<Static>().is_some_and(|check| check.result)
    };
    match checks {
        [only] => {
            matches!(only.effect, Effect::AuthorizeIf | Effect::AuthorizeUnless) && asks(only)
        }
        [first, last] => {
            matches!(first.effect, Effect::ForbidIf | Effect::ForbidUnless)
                && asks(first)
                && (always(last) || asks(last))
        }
        _ => false,
    }
}
/// Only for policies without a description. The checks are listed below it anyway.
fn title(policy: &policy::Policy, conditions: &[Text]) -> Text {
    let all = |effect| policy.checks.iter().all(|check| check.effect == effect);
    let checks =
        |phrase: phrases::Phrase, checks: Several| phrase.with([("checks", checks.into())]);
    let (allowed_if, allowed_unless) = match policy.bypass {
        true => (phrases::ALWAYS_ALLOWED_IF, phrases::ALWAYS_ALLOWED_UNLESS),
        false => (phrases::ALLOWED_IF, phrases::ALLOWED_UNLESS),
    };
    if only_asks_for_actor(&policy.checks) {
        return phrases::SIGNED_IN_MAY.into();
    }
    if let [only] = policy.checks.as_slice()
        && let Some(check) = only.check.downcast::<Static>()
    {
        let allows = matches!(only.effect, Effect::AuthorizeIf | Effect::ForbidUnless);
        let is_allowed = check.result == allows;
        return match (is_allowed, conditions) {
            (true, []) => phrases::EVERYBODY_MAY.into(),
            (false, []) => phrases::NOBODY_MAY.into(),
            (true, conditions) => checks(allowed_if, Several::All(conditions.to_vec())),
            (false, conditions) => checks(phrases::FORBIDDEN_IF, Several::All(conditions.to_vec())),
        };
    }
    let texts: Vec<Text> = policy.checks.iter().map(|check| condition(&check.check)).collect();
    let title = if all(Effect::AuthorizeIf) {
        checks(allowed_if, Several::Any(texts))
    } else if all(Effect::AuthorizeUnless) {
        checks(allowed_unless, Several::All(texts))
    } else {
        return phrases::SEVERAL_CHECKS.into();
    };
    match title.to_string().chars().count() > 90 {
        true => phrases::SEVERAL_CHECKS.into(),
        false => title,
    }
}
