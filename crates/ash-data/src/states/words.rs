//! Transitions in words, for Ash Studio.

use crate::names;
use ash::describe::{Feature, FeatureKind, Place, Said, StateMachine, Transition};
use ash::{Atom, Labels, Resource};

pub(super) fn feature(
    resource: Resource,
    machine: &StateMachine,
    transition: &Transition,
) -> Feature {
    let name = |state: &Atom| {
        let known = machine.states.iter().find(|(name, _)| name == state);
        names::said(known.map(|(_, labels)| labels).unwrap_or(&Labels::default()), *state)
    };
    let title = Said::new(
        "{resource} 상태 변경: {from} → {to}",
        "{resource}の状態を変更：{from} → {to}",
        "{resource} goes from {from} to {to}",
        "{resource}狀態變更：{from} → {to}",
        "{resource}状态变更：{from} → {to}",
    )
    .with("resource", names::of_resource(resource))
    .with("from", names::one_of(transition.from.iter().map(name)))
    .with("to", names::one_of(transition.to.iter().map(name)));
    let code = |states: &[Atom]| match states {
        [state] => format!(":{state}"),
        _ => {
            let names: Vec<String> = states.iter().map(|state| format!(":{state}")).collect();
            format!("[{}]", names.join(", "))
        }
    };
    let (from, to) = (code(&transition.from), code(&transition.to));
    // An example of what a client reads.
    let to_name = transition.to.first().map(Atom::as_str).unwrap_or_default();
    let refused = |name: &&Atom| !transition.from.contains(name) && **name != to_name;
    let other = machine.states.iter().map(|(name, _)| name).find(refused);
    let other = other.map_or(to_name, Atom::as_str);
    Feature::new(Place::Logic, FeatureKind::State, title)
        .code(format!("transition :{}, from: {from}, to: {to}", transition.action))
        .case(
            Said::new(
                "다른 상태이면",
                "ほかの状態の場合",
                "In any other state",
                "處於其他狀態時",
                "处于其他状态时",
            ),
            Said::new(
                "변경 없이 거절합니다",
                "何も変更せずに拒否します",
                "The call is refused, and nothing changes",
                "拒絕請求，資料不會變更",
                "拒绝请求，数据不会改变",
            ),
        )
        .note(Said::new(
            "동시에 호출해도 한 번만 성공합니다",
            "同時に呼び出されても、成功するのは1回だけです",
            "Of several calls at the same time, only one succeeds",
            "同時有多個請求時，只有一個會成功",
            "同时有多个请求时，只有一个会成功",
        ))
        .refuses(422, "invalid", &format!("can not go from {other} to {to_name}"))
}
