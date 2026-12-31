//! What needs something outside of the resources: a queue for jobs, and a store that all servers
//! share. The extensions describe what they do, so none of them has to be known here.

use super::{Finding, few, member};
use crate::describe::{Feature, FeatureKind, Trigger, TriggerKind};
use crate::{Action, Resource, later};

/// What extensions and changes say about an action.
fn described(resource: Resource, action: &'static Action) -> (Vec<Feature>, Vec<Trigger>) {
    let (mut features, mut triggers) = (vec![], vec![]);
    for extension in resource.extensions() {
        let described = extension.describe_action(resource, action);
        features.extend(described.features);
        triggers.extend(described.triggers);
    }
    for def in resource.action_changes(action) {
        features.extend(def.change.features(resource, action));
    }
    (features, triggers)
}
/// The names of the actions for which something is true.
fn actions(
    resources: &[Resource],
    is_wanted: impl Fn(&[Feature], &[Trigger]) -> bool,
) -> Vec<String> {
    let of_resource = |resource: &Resource| {
        let resource = *resource;
        let wanted = resource.actions().iter().filter(|action| {
            let (features, triggers) = described(resource, action);
            is_wanted(&features, &triggers)
        });
        wanted.map(|action| member(resource, action.name)).collect::<Vec<_>>()
    };
    resources.iter().flat_map(of_resource).collect()
}

/// Whether there is a queue for what runs later or at certain times.
pub(super) fn jobs(resources: &[Resource]) -> Vec<Finding> {
    if later::has_queue() {
        return vec![];
    }
    let has_job = |features: &[Feature], triggers: &[Trigger]| {
        features.iter().any(|feature| feature.kind == FeatureKind::Job)
            || triggers.iter().any(|trigger| trigger.kind != TriggerKind::Webhook)
    };
    let actions = actions(resources, has_job);
    if actions.is_empty() {
        return vec![];
    }
    vec![Finding::warning(
        format!(
            "These need a queue for jobs, and none is set where Ash is configured: {}.",
            few(&actions)
        ),
        "Call `ash_jobs::use_database()` in the function that configures Ash, and start an \
         `ash_jobs::Worker` in at least one server, see docs/jobs.md. A queue in memory loses \
         its jobs when the program ends.",
    )]
}
/// Whether something is shared by all servers.
pub(super) fn store(resources: &[Resource]) -> Vec<Finding> {
    let uses_store = |features: &[Feature], _: &[Trigger]| {
        let kinds = [FeatureKind::Cache, FeatureKind::Limit, FeatureKind::Lock];
        features.iter().any(|feature| kinds.contains(&feature.kind))
    };
    let actions = actions(resources, uses_store);
    if actions.is_empty() {
        return vec![];
    }
    vec![Finding::hint(
        format!("These have a cache, a limit or a lock, which servers share: {}.", few(&actions)),
        "With more than one server, call `ash_store::set(Redis::connect(..)?)` before anything \
         else runs, see docs/redis.md. One server alone needs nothing.",
    )]
}
