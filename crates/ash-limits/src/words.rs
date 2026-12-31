//! Limits and locks in words, for Ash Studio.

use crate::rules::{Kind, Rule};
use ash::describe::{Feature, FeatureKind, Place, Said};
use ash::resource::Action;
use ash::{Atom, Resource};

pub(crate) fn describe(rule: &Rule, resource: Resource, action: &Action) -> Feature {
    let whose = whose(rule, resource, action);
    let feature = match rule.kind {
        Kind::Limit { to, per } => {
            let title = match whose {
                Some(whose) => limit_for_each(to, per).with("whose", whose),
                None => limit(to, per),
            };
            Feature::new(Place::Allowed, FeatureKind::Limit, title)
        }
        Kind::Lock { wait, .. } => {
            let title = match whose {
                Some(whose) => Said::new(
                    "{whose}마다 한 번에 하나만 실행",
                    "{whose}ごとに同時に 1 つだけ実行",
                    "Only one at a time for each {whose}",
                    "每個{whose}同時只執行一個",
                    "每个{whose}同时只执行一个",
                )
                .with("whose", whose),
                None => Said::new(
                    "한 번에 하나만 실행",
                    "同時に 1 つだけ実行",
                    "Only one at a time",
                    "同時只執行一個",
                    "同时只执行一个",
                ),
            };
            Feature::new(Place::Allowed, FeatureKind::Lock, title).case(
                Said::new(
                    "이미 실행 중이면",
                    "すでに実行中の場合",
                    "When it is already running",
                    "已在執行時",
                    "已在运行时",
                ),
                already_running(wait),
            )
        }
    };
    let by_actor =
        rule.by.iter().any(|by| by.as_str() == "actor" && !is_input(*by, resource, action));
    let feature = match by_actor {
        true => feature.note(Said::new(
            "로그인하지 않았으면 IP 주소로 구분합니다",
            "ログインしていない場合は IP アドレスで区別します",
            "Without a signed-in user, the IP address counts",
            "未登入時，以 IP 位址區分",
            "未登录时，按 IP 地址区分",
        )),
        false => feature,
    };
    let refused = "too many requests, try again later";
    feature.code(code(rule)).refuses(429, "too_many_requests", refused)
}

fn already_running(wait: u64) -> Said {
    if wait == 0 {
        return Said::new(
            "바로 거절합니다",
            "すぐに断ります",
            "The call is refused at once",
            "立即拒絕",
            "立即拒绝",
        );
    }
    Said::new(
        "최대 {wait}초 기다린 뒤 거절합니다",
        "最大 {wait} 秒待ってから断ります",
        "The call waits for up to {wait} s, and is then refused",
        "最多等待 {wait} 秒，之後拒絕",
        "最多等待 {wait} 秒，之后拒绝",
    )
    .with("wait", wait.to_string())
}

fn limit(to: u64, per: u64) -> Said {
    let said = Said::new(
        "모두 합쳐 {per} {to}번까지",
        "全体で {per} {to} 回まで",
        "At most {to} {per} in total",
        "全部合計{per}最多 {to} 次",
        "全部合计{per}最多 {to} 次",
    );
    said.with("to", times(to)).with("per", period(per))
}
fn limit_for_each(to: u64, per: u64) -> Said {
    let said = Said::new(
        "{whose}마다 {per} {to}번까지",
        "{whose}ごとに {per} {to} 回まで",
        "At most {to} {per} for each {whose}",
        "每個{whose}{per}最多 {to} 次",
        "每个{whose}{per}最多 {to} 次",
    );
    said.with("to", times(to)).with("per", period(per))
}
fn times(to: u64) -> Said {
    let english = match to {
        1 => "once".to_owned(),
        2 => "twice".to_owned(),
        _ => format!("{to} times"),
    };
    let to = to.to_string();
    Said::new(&to, &to, &english, &to, &to)
}
fn period(seconds: u64) -> Said {
    let (number, unit) = match seconds {
        _ if seconds.is_multiple_of(86_400) => (seconds / 86_400, 3),
        _ if seconds.is_multiple_of(3600) => (seconds / 3600, 2),
        _ if seconds.is_multiple_of(60) => (seconds / 60, 1),
        _ => (seconds, 0),
    };
    let ko = ["초에", "분에", "시간에", "일에"][unit];
    let ja = [" 秒間に", " 分間に", " 時間に", " 日に"][unit];
    let en = ["second", "minute", "hour", "day"][unit];
    let zh_tw = ["秒", "分鐘", "小時", "天"][unit];
    let zh_cn = ["秒", "分钟", "小时", "天"][unit];
    if number == 1 {
        return Said::new(
            &format!("1{ko}"),
            &format!("1{ja}"),
            &format!("per {en}"),
            &format!("每{zh_tw}"),
            &format!("每{zh_cn}"),
        );
    }
    Said::new(
        &format!("{number}{ko}"),
        &format!("{number}{ja}"),
        &format!("in {number} {en}s"),
        &format!("每 {number} {zh_tw}"),
        &format!("每 {number} {zh_cn}"),
    )
}

/// `user`, or `user and IP address`.
fn whose(rule: &Rule, resource: Resource, action: &Action) -> Option<Said> {
    let by = rule.by.iter().filter(|by| by.as_str() != "everybody");
    let nouns = by.map(|by| noun(*by, resource, action));
    nouns.reduce(|first, second| {
        let both = Said::new(
            "{first}·{second}",
            "{first}・{second}",
            "{first} and {second}",
            "{first}與{second}",
            "{first}与{second}",
        );
        both.with("first", first).with("second", second)
    })
}
fn noun(by: Atom, resource: Resource, action: &Action) -> Said {
    if is_input(by, resource, action) {
        let argument = action.argument(by).map(|argument| &argument.labels);
        let labels = argument.or_else(|| resource.attribute(by).map(|attribute| &attribute.labels));
        let labels = labels.cloned().unwrap_or_default().or_usual(by.as_str());
        return match labels.is_empty() {
            true => {
                let name = Said::new("{name}", "{name}", "{name}", " {name} ", " {name} ");
                name.with("name", by.as_str())
            }
            false => Said::named(labels),
        };
    }
    match by.as_str() {
        "actor" => Said::new("사용자", "ユーザー", "user", "使用者", "用户"),
        "tenant" => Said::new("테넌트", "テナント", "tenant", "租戶", "租户"),
        _ => Said::new("IP 주소", "IP アドレス", "IP address", " IP 位址", " IP 地址"),
    }
}
fn is_input(by: Atom, resource: Resource, action: &Action) -> bool {
    use ash::resource::ActionType::{Action as Generic, Read};
    action.argument(by).is_some()
        || (!matches!(action.type_, Read | Generic) && resource.attribute(by).is_some())
}

/// As it is written in the section.
fn code(rule: &Rule) -> String {
    let by = match &rule.by[..] {
        [] => String::new(),
        [by] => format!(", by: :{by}"),
        many => {
            let names: Vec<String> = many.iter().map(|by| format!(":{by}")).collect();
            format!(", by: [{}]", names.join(", "))
        }
    };
    let action = rule.action;
    match rule.kind {
        Kind::Limit { to, per } => format!("limit :{action}, to: {to}, per: {per}{by}"),
        Kind::Lock { time, wait: 0 } => format!("lock :{action}, for: {time}{by}"),
        Kind::Lock { time, wait } => format!("lock :{action}, for: {time}, wait: {wait}{by}"),
    }
}
