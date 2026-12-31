//! Verifiers for policies, pub sub, and implementations of generic actions.

use super::Report;
use crate::notifier::pub_sub::{PublicationTransform, PublishOn};
use crate::resource::*;

pub(super) const POLICY_AUTHORIZER: &str = "Ash.Policy.Authorizer";
const PUB_SUB: &str = "Ash.Notifier.PubSub";

pub(super) fn policies(resource: Resource, report: &mut Report) {
    let policies = &resource.def().dsl.policies;
    let has_field_policies = !policies.field_policies.is_empty();
    if policies.entries.is_empty() && !has_field_policies {
        return;
    }
    if !resource.authorizers().iter().any(|a| a.name() == POLICY_AUTHORIZER) {
        report.error(resource.error(
            &[],
            "Policies were defined, but `PolicyAuthorizer` was not found in `authorizers`.\n\
             Please add it to the `authorizers` list,\n\
             otherwise policies would not be applied to actions.\n\n\
             For example:\n\n    authorizers: [PolicyAuthorizer]\n",
        ));
    }
    if has_field_policies && resource.primary_action(ActionType::Read).is_none() {
        report.error(resource.error(
            &["field_policies"],
            format!(
                "`field_policies` were defined on `{resource:?}`, but the\n\
                 resource has no primary read action.\n\n\
                 Field policies are applied through the read pipeline — they get\n\
                 injected as calculations on the underlying read query whenever a\n\
                 record is loaded. Without a primary read action there is no\n\
                 pipeline for that injection to run through, which means the\n\
                 policies you defined would silently fail to scrub forbidden fields.\n\n\
                 Add a primary read action, for example:\n\n    \
                 actions {{\n      defaults [:read]\n    }}\n\n\
                 or mark one of your existing read actions as `primary?: true`.\n"
            ),
        ));
    }
}

pub(super) fn pub_sub(resource: Resource, report: &mut Report) {
    let Some(pub_sub) = &resource.def().dsl.pub_sub else { return };
    let is_registered = resource.notifiers().iter().any(|n| n.name() == PUB_SUB)
        || (resource.actions().iter())
            .any(|action| action.notifiers.iter().any(|n| n.name() == PUB_SUB));
    if !is_registered {
        report.warn(format!(
            "Publications were defined, but `PubSub` was not found in `notifiers` for \
             {resource:?}.\n\
             Please add it to the `notifiers` list,\n\
             otherwise no notifications would be published.\n\n\
             For example:\n\n    notifiers: [PubSub]\n\n\
             If you only want some actions to publish, add it to those actions' `notifiers` \
             option.\n\
             If you send notifications to it yourself with `for`, you can ignore this warning.\n"
        ));
    }
    for publication in &pub_sub.publications {
        let on = match &publication.on {
            PublishOn::Action(name) => *name,
            PublishOn::Type(type_) => type_.as_atom(),
        };
        let path = ["pub_sub", "publish", on.as_str()];
        if let PublishOn::Action(name) = &publication.on {
            match resource.action(*name) {
                None => report.error(resource.error(
                    &path,
                    format!(
                        "Non-existent action {resource:?}.{name} referenced in `pub_sub` \
                         notifier.\n"
                    ),
                )),
                Some(action) if action.type_ == ActionType::Action => {
                    report.error(resource.error(
                        &path,
                        format!(
                            "Invalid action {resource:?}.{name} referenced in `pub_sub` \
                             notifier.\n\n\
                             Only create, update and destroy actions emit notifications, not \
                             generic actions.\n"
                        ),
                    ));
                }
                Some(_) => {}
            }
        }
        if let Some(PublicationTransform::Calculation(name)) = &publication.transform
            && !resource.def().calculations_by_name.contains_key(name)
        {
            report.error(resource.error(
                &path,
                format!(
                    "Publication references calculation `{name}` as transform, but no such \
                     calculation exists on `{resource:?}`.\n"
                ),
            ));
        }
    }
}

/// Generic actions have all arguments that their implementation, such as a reactor, needs.
pub(super) fn implementation_inputs(resource: Resource, report: &mut Report) {
    for action in resource.actions() {
        let Some(run) = &action.run else { continue };
        if let Err(error) = run.verify() {
            report.error(error);
        }
        let mut missing: Vec<String> = (run.required_inputs().into_iter())
            .filter(|name| action.argument(*name).is_none())
            .map(|name| format!("`{name:?}`"))
            .collect();
        missing.sort();
        if !missing.is_empty() {
            report.error(resource.error(
                &["actions", "action", &action.name],
                format!(
                    "You need to provide arguments for all the Reactor's inputs.  Missing {}",
                    missing.join(", ")
                ),
            ));
        }
    }
}
