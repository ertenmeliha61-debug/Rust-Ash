//! What jobs do, in words, and how they are going.

use crate::entry::{DEFAULT_ATTEMPTS, State, now};
use crate::run_later::{RunLater, changes_of};
use crate::section::{Plan, PlanKind, plans};
use crate::store::{Group, Store};
use crate::words::duration;
use ash::describe::{
    ActionDescription, Feature, FeatureKind, Filling, Place, Runs, Said, Trigger, TriggerKind,
};
use ash::prelude::*;

/// What jobs have to do with an action: its schedules and triggers, and the actions that it runs later.
///
/// The extension [`Jobs`](crate::Jobs) says the same. This is for resources that use
/// [`run_later`](crate::run_later) without it.
pub fn action(resource: Resource, action: &Action) -> ActionDescription {
    // A verifier reports what is wrong with them.
    let plans = plans(resource).unwrap_or_default();
    let plans = plans.iter().filter(|plan| plan.action == action.name).map(trigger);
    let changes = changes_of(resource, action);
    ActionDescription {
        features: changes.into_iter().map(|change| feature(resource, change)).collect(),
        triggers: plans.collect(),
    }
}
fn trigger(plan: &Plan) -> Trigger {
    let (kind, condition, mut notes) = match &plan.kind {
        PlanKind::Schedule { overlap, .. } => {
            let once = Said::new(
                "서버가 여러 대여도 한 번만 실행됩니다",
                "サーバーが何台あっても、実行は1回だけです",
                "Runs once, however many servers there are",
                "無論有幾台伺服器，都只會執行一次",
                "无论有多少台服务器，都只执行一次",
            );
            let skips = Said::new(
                "이전 실행이 끝나지 않았으면 건너뜁니다",
                "前回の実行が終わっていなければスキップします",
                "Skipped while the last run still goes on",
                "若上一次尚未執行完畢，則跳過這一次",
                "如果上一次还没执行完，则跳过本次",
            );
            let notes = if *overlap { vec![once] } else { vec![once, skips] };
            (TriggerKind::Schedule, None, notes)
        }
        PlanKind::Trigger { condition } => {
            let each = Said::new(
                "조건에 맞는 레코드마다 한 번씩 실행하며, 실행 직전에 조건을 다시 확인합니다",
                "条件に合うレコードごとに実行し、直前に条件をもう一度確認します",
                "Runs for each record that matches, and checks the condition again right before",
                "對每筆符合條件的資料各執行一次，執行前會再次確認條件",
                "对每条符合条件的记录各执行一次，执行前会再次检查条件",
            );
            (TriggerKind::Condition, Some(format!("{condition:?}")), vec![each])
        }
    };
    notes.push(attempts(plan.max_attempts));
    Trigger {
        kind,
        name: plan.name,
        title: plan.cron.describe(),
        code: Some(plan.cron.to_string()),
        timezone: plan.cron.needs_timezone().then(|| plan.timezone_name.clone()),
        condition,
        notes,
    }
}
pub(crate) fn feature(resource: Resource, change: &RunLater) -> Feature {
    let target = change.target(resource);
    let labels = target.action(change.action).map(|action| action.labels.clone());
    let name = match labels.filter(|labels| labels.get("en").is_some()) {
        Some(labels) => Filling::Said(Said::named(labels)),
        None => Filling::Code(change.action.to_string()),
    };
    let title = if change.wait.is_zero() {
        Said::new(
            "백그라운드에서 ‘{action}’ 실행",
            "バックグラウンドで「{action}」を実行",
            "Run “{action}” in the background",
            "在背景執行「{action}」",
            "在后台执行“{action}”",
        )
    } else {
        Said::new(
            "{wait} 뒤에 ‘{action}’ 실행",
            "{wait}後に「{action}」を実行",
            "Run “{action}” after {wait}",
            "{wait}後執行「{action}」",
            "{wait}后执行“{action}”",
        )
        .with("wait", duration(change.wait))
    };
    let only_if = Said::new(
        "이 액션이 성공했을 때만 실행됩니다",
        "このアクションが成功した場合だけ実行されます",
        "Only when this action succeeds",
        "只有在這個動作成功時才會執行",
        "仅在此操作成功时执行",
    );
    let runs_later = Said::new("나중에 실행", "後で実行", "runs later", "稍後執行", "稍后执行");
    let feature = Feature::new(Place::After, FeatureKind::Job, title.with("action", name))
        .code(format!("run_later(:{})", change.action))
        .note(only_if)
        .note(attempts(change.max_attempts.unwrap_or(DEFAULT_ATTEMPTS)))
        .link(target, Some(change.action), runs_later);
    let as_system = Said::new(
        "요청한 사용자가 아닌 시스템 권한으로 실행됩니다",
        "リクエストしたユーザーではなく、システムの権限で実行されます",
        "Runs as the system, and not as the user who has asked",
        "以系統身分執行，而不是發出請求的使用者",
        "以系统身份执行，而不是发出请求的用户",
    );
    if change.as_system { feature.note(as_system) } else { feature }
}
fn attempts(count: u32) -> Said {
    if count == 1 {
        return Said::new(
            "실패해도 다시 시도하지 않습니다",
            "失敗しても再試行しません",
            "Not tried again when it fails",
            "失敗時不會重試",
            "失败后不会重试",
        );
    }
    let said = Said::new(
        "실패하면 간격을 늘려 가며 최대 {count}번까지 시도합니다",
        "失敗した場合は、間隔を空けながら最大{count}回まで試します",
        "Tried up to {count} times when it fails, with longer and longer pauses",
        "失敗時會逐漸拉長間隔重試，最多執行 {count} 次",
        "失败时会逐渐延长间隔重试，最多执行 {count} 次",
    );
    said.with("count", count.to_string())
}

/// How all jobs are going, for the page about the backend.
pub(crate) fn runs(plans: &[Plan], store: &dyn Store) -> Result<Vec<Runs>> {
    let mut groups = store.groups()?;
    let mut runs = vec![];
    for plan in plans {
        let is_same = |group: &Group| {
            group.resource == plan.resource.name()
                && group.action == plan.action
                && group.trigger == Some(plan.name)
        };
        let group = groups.iter().position(is_same).map(|index| groups.swap_remove(index));
        let next = plan.cron.next(now(), &plan.timezone);
        let mut run = runs_of(plan.resource, plan.action, Some(plan.name), group.as_ref());
        run.next = next;
        runs.push(run);
    }
    for group in &groups {
        // Jobs of other programs with the same queue.
        let Some(resource) = Resource::lookup(group.resource) else { continue };
        runs.push(runs_of(resource, group.action, group.trigger, Some(group)));
    }
    Ok(runs)
}
fn runs_of(resource: Resource, action: Atom, trigger: Option<Atom>, group: Option<&Group>) -> Runs {
    let last = group.and_then(|group| group.last.as_ref());
    let worked = last.and_then(|last| match last.state {
        State::Done => Some(true),
        State::Dead | State::Waiting => Some(false),
        State::Running | State::Cancelled => None,
    });
    Runs {
        resource,
        action,
        trigger,
        next: group.and_then(|group| group.next),
        last: last.and_then(|last| last.started_at),
        worked,
        error: last.and_then(|last| last.error.clone()),
        waiting: group.map_or(0, |group| group.waiting),
        running: group.map_or(0, |group| group.running),
        failed: group.map_or(0, |group| group.dead),
    }
}
