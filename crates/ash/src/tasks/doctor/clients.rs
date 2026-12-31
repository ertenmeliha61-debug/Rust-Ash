//! What clients can do and see. A resource says so with the extension `Expose` of `ash-api`, which is
//! only known by its name here.

use super::{Finding, few};
use crate::policy::checks::{ActionName, ActionTypeIs, PrivateAction, ResourceIs, Static};
use crate::policy::{CheckRef, Effect, Policy, PolicyCheck};
use crate::resource::{ActionType, Argument};
use crate::{Action, Atom, Resource, Value};
use std::sync::Arc;

/// The actions that clients can call. `None` when the resource is not for them.
fn exposed(resource: Resource) -> Option<Vec<&'static Arc<Action>>> {
    if !resource.extensions().iter().any(|e| e.name() == "Ash.Api.Expose") {
        return None;
    }
    let names = resource.section_option("api", "actions").and_then(Value::as_list);
    let names = names.unwrap_or_default().iter().filter_map(Value::as_atom);
    Some(names.filter_map(|name| resource.action(name)).collect())
}
fn names<'a>(actions: impl IntoIterator<Item = &'a Arc<Action>>) -> Vec<String> {
    actions.into_iter().map(|action| action.name.to_string()).collect()
}
fn changes_records(action: &Action) -> bool {
    matches!(action.type_, ActionType::Create | ActionType::Update | ActionType::Destroy)
}

/// Whether something decides who may do what.
pub(super) fn access(resources: &[Resource]) -> Vec<Finding> {
    let mut found = vec![];
    for resource in resources {
        let Some(actions) = exposed(*resource).filter(|actions| !actions.is_empty()) else {
            continue;
        };
        let subject = resource.name().to_string();
        let mut add = |finding: Finding| found.push(finding.about(subject.as_str()));
        if resource.authorizers().is_empty() {
            let all = few(&names(actions.iter().copied()));
            let help = format!(
                "Run `cargo ash extend {} policies`, and add `policies {{ .. }}`. When it is for \
                 everybody, say so with `policy always() {{ authorize_if always() }}`.",
                resource.name()
            );
            // Somebody may have forgotten that these can write, too
            add(match actions.iter().any(|action| action.type_ != ActionType::Read) {
                true => {
                    Finding::error(format!("Everybody can call {all}: it has no authorizer."), help)
                }
                false => Finding::warning(
                    format!("Everybody can read it with {all}: it has no authorizer."),
                    help,
                ),
            });
            continue;
        }
        let policies = policies(*resource);
        let is_only_policies =
            resource.authorizers().iter().all(|a| a.name() == "Ash.Policy.Authorizer");
        if !is_only_policies {
            continue;
        }
        if policies.is_empty() {
            add(Finding::error(
                "Nobody is allowed to do anything: it has no policies.",
                "Add `policies { .. }`, such as `policy action_type(:read) { authorize_if \
                 actor_present() }`.",
            ));
            continue;
        }
        let is_open = |action: &&&Arc<Action>| {
            changes_records(action) && allows_everybody(&policies, *resource, action)
        };
        let open = names(actions.iter().filter(is_open).copied());
        if !open.is_empty() {
            add(Finding::hint(
                format!("The policies always allow {}, also without signing in.", few(&open)),
                "If that is not meant, use `authorize_if actor_present()` or a condition. If it \
                 is, think about a limit for the number of calls, see docs/limits.md.",
            ));
        }
    }
    found
}
fn policies(resource: Resource) -> Vec<Policy> {
    let of_domain = resource.domain().map(|domain| domain.dsl.policies.resolve());
    of_domain.unwrap_or_default().into_iter().chain(resource.dsl.policies.resolve()).collect()
}
/// Whether the policies let everybody call an action, whoever it is and whatever the record is.
fn allows_everybody(policies: &[Policy], resource: Resource, action: &Action) -> bool {
    let decide = |check: &CheckRef| decide(check, resource, action);
    let mut applies = false;
    for policy in policies {
        let conditions: Vec<Option<bool>> = policy.condition.iter().map(decide).collect();
        if conditions.contains(&Some(false)) {
            continue;
        }
        let is_certain = !conditions.contains(&None);
        match (policy.bypass, always_passes(&policy.checks, decide)) {
            (true, true) if is_certain => return true,
            (true, _) => {}
            (false, true) => applies |= is_certain,
            (false, false) => return false,
        }
    }
    applies
}
/// Whether one check allows it in any case, and none before it can refuse.
fn always_passes(checks: &[PolicyCheck], decide: impl Fn(&CheckRef) -> Option<bool>) -> bool {
    let is_allowing =
        |c: &&PolicyCheck| matches!(c.effect, Effect::AuthorizeIf | Effect::AuthorizeUnless);
    checks
        .iter()
        .take_while(is_allowing)
        .any(|check| decide(&check.check) == Some(check.effect == Effect::AuthorizeIf))
}
/// The result of a check that only looks at which action it is.
fn decide(check: &CheckRef, resource: Resource, action: &Action) -> Option<bool> {
    if let Some(check) = check.downcast::<ActionName>() {
        Some(check.names.contains(&action.name))
    } else if let Some(check) = check.downcast::<ActionTypeIs>() {
        Some(check.types.contains(&action.type_))
    } else if let Some(check) = check.downcast::<ResourceIs>() {
        Some(check.resources.iter().filter_map(|other| other.try_get()).any(|r| r == resource))
    } else if let Some(check) = check.downcast::<Static>() {
        Some(check.result)
    } else {
        check.downcast::<PrivateAction>().map(|_| !action.public)
    }
}

/// Whether clients get records in pages with a limit.
pub(super) fn pages(resources: &[Resource]) -> Vec<Finding> {
    let mut found = vec![];
    for resource in resources {
        let has_no_limit = |action: &&Arc<Action>| {
            let limit = action.pagination.as_ref().and_then(|pages| pages.max_page_size);
            action.type_ == ActionType::Read && !action.get && limit.is_none()
        };
        let actions = exposed(*resource).unwrap_or_default();
        let actions = names(actions.into_iter().filter(has_no_limit));
        if !actions.is_empty() {
            let finding = Finding::hint(
                format!(
                    "{} has no `max_page_size` of its own. Only the limit of the interface counts.",
                    few(&actions)
                ),
                "Add `pagination keyset?: true, max_page_size: 100`. With keysets, the last page \
                 is as fast as the first one.",
            );
            found.push(finding.about(resource.name().as_str()));
        }
    }
    found
}

/// What should not be shown, neither to clients nor in the log.
pub(super) fn secrets(resources: &[Resource]) -> Vec<Finding> {
    let mut found = vec![];
    for resource in resources {
        let is_exposed = exposed(*resource).is_some();
        for attribute in resource.attributes() {
            let subject = format!("{}.{}", resource.name(), attribute.name);
            let finding = if attribute.sensitive && attribute.public {
                Finding::warning(
                    "It is `sensitive?` and `public?`, so clients can read it.",
                    "Remove `public? true`. Actions can still accept it.",
                )
            } else if !attribute.sensitive && is_secret(attribute.name, &attribute.type_.name()) {
                let problem = match is_exposed && attribute.public {
                    true => "It looks like a secret, and clients can read it.",
                    false => "It looks like a secret, but is shown in logs and errors.",
                };
                let help = match attribute.public {
                    true => "Remove `public? true`, and add `sensitive? true`.",
                    false => "Add `sensitive? true`.",
                };
                match is_exposed && attribute.public {
                    true => Finding::error(problem, help),
                    false => Finding::warning(problem, help),
                }
            } else {
                continue;
            };
            found.push(finding.about(subject));
        }
        for action in resource.actions() {
            let is_shown = |argument: &&Argument| {
                !argument.sensitive && is_secret(argument.name, &argument.type_.name())
            };
            for argument in action.arguments.iter().filter(is_shown) {
                let finding = Finding::warning(
                    format!(
                        "The argument `{}` looks like a secret, but is shown in logs and errors.",
                        argument.name
                    ),
                    "Add `sensitive? true`.",
                );
                found.push(finding.about(format!("{}.{}", resource.name(), action.name)));
            }
        }
    }
    found
}
/// `password_hash`, but not `password_changed_at` or `has_password`.
fn is_secret(name: Atom, type_: &str) -> bool {
    const SECRETS: &[&str] = &["password", "passwd", "token", "secret", "api_key", "private_key"];
    // Numbers, times and flags only say something about a secret, and some types hide it themselves
    let holds_text = ["String", "Atom", "Binary", "Term"].iter().any(|kind| type_.ends_with(kind))
        || !type_.starts_with("Ash.Type.");
    let name = name.trim_end_matches('?');
    let stored = ["_hash", "_digest", "_encrypted"].iter().find_map(|end| name.strip_suffix(end));
    let name = stored.unwrap_or(name);
    let is_word = |secret: &&str| {
        name.strip_suffix(*secret).is_some_and(|rest| rest.is_empty() || rest.ends_with('_'))
    };
    holds_text && SECRETS.iter().any(is_word)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TypeRef;

    #[test]
    fn secrets_are_known_by_their_name() {
        let is_secret = |name: &str, type_: &str| {
            super::is_secret(Atom::new(name), &TypeRef::from(type_).name())
        };
        for name in ["password", "password_hash", "hashed_password", "reset_token", "api_key"] {
            assert!(is_secret(name, "string"), "{name}");
        }
        for name in ["token_count", "secretary", "password_hint", "monkey", "broken"] {
            assert!(!is_secret(name, "string"), "{name}");
        }
        assert!(is_secret("token", "ci_string") && !is_secret("has_password", "boolean"));
    }
}
