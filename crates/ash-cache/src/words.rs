//! What the cache does, in words.

use crate::{Rule, is_cached, rules};
use ash::describe::{ActionDescription, Feature, FeatureKind, Place, Said};
use ash::resource::{Action, ActionType};
use ash::{Labels, Resource};

pub(crate) fn describe(resource: Resource, action: &Action) -> ActionDescription {
    let description = ActionDescription::default();
    match action.type_ {
        ActionType::Read => match rules(resource).find(|rule| rule.action == action.name) {
            Some(rule) => description.feature(uses(resource, &rule)),
            None => description,
        },
        ActionType::Create | ActionType::Update | ActionType::Destroy if is_cached(resource) => {
            description.feature(clears(resource))
        }
        _ => description,
    }
}

fn uses(resource: Resource, rule: &Rule) -> Feature {
    let seconds = rule.ttl.as_secs();
    let title = Said::new(
        "캐시를 {time} 동안 사용",
        "キャッシュを{time}使用",
        "Use the cache for {time}",
        "使用快取 {time}",
        "使用缓存 {time}",
    );
    let mut feature = Feature::new(
        Place::Run,
        FeatureKind::Cache,
        title.with("time", time(seconds)),
    )
    .case(
        Said::new(
            "캐시에 있으면",
            "キャッシュにある場合",
            "When it is there",
            "快取中有資料時",
            "缓存中有数据时",
        ),
        Said::new(
            "데이터베이스를 조회하지 않고 바로 반환합니다",
            "データベースに問い合わせず、そのまま返します",
            "Give it back without asking the database",
            "不查詢資料庫，直接回傳",
            "不查询数据库，直接返回",
        ),
    )
    .case(
        Said::new(
            "캐시에 없으면",
            "キャッシュにない場合",
            "When it is not",
            "快取中沒有資料時",
            "缓存中没有数据时",
        ),
        Said::new(
            "데이터베이스에서 읽고 캐시에 저장합니다",
            "データベースから読み取り、キャッシュに保存します",
            "Read it from the database and keep it",
            "從資料庫讀取，並存入快取",
            "从数据库读取，并存入缓存",
        ),
    )
    .note(Said::new(
        "조건, 정렬, 페이지와 볼 수 있는 범위가 같을 때만 결과를 함께 씁니다",
        "条件、並び順、ページ、閲覧できる範囲がすべて同じときだけ、結果を共有します",
        "A result is only shared when the filter, order, page and what one may see are the same",
        "只有篩選條件、排序、頁面與可檢視的範圍都相同時，才會共用結果",
        "只有筛选条件、排序、页面和可查看的范围都相同时，才会共用结果",
    ))
    .note(
        Said::new(
            "{resource} 데이터나 이 조회에 쓰이는 다른 데이터가 바뀌면 캐시를 바로 비웁니다",
            "{resource}や、この取得で使う他のデータが変わると、キャッシュはすぐに消えます",
            "Cleared at once when {resource} changes, or other data that this read uses",
            "{resource}或此查詢用到的其他資料一有變更，就會立即清除快取",
            "{resource}或此查询用到的其他数据一有变更，就会立即清除缓存",
        )
        .with("resource", named(resource)),
    );
    let sensitive = if rule.sensitive { ", sensitive?: true" } else { "" };
    feature = feature.code(format!("action :{}, ttl: {seconds}{sensitive}", rule.action));
    let label =
        Said::new("캐시를 비움", "キャッシュを消去", "clears the cache", "清除快取", "清除缓存");
    for action in resource.actions() {
        if matches!(action.type_, ActionType::Create | ActionType::Update | ActionType::Destroy) {
            feature = feature.link(resource, Some(action.name), label.clone());
        }
    }
    feature
}

fn clears(resource: Resource) -> Feature {
    let title = Said::new(
        "{resource} 캐시 비우기",
        "{resource}のキャッシュを消去",
        "Clear the cache of {resource}",
        "清除{resource}的快取",
        "清除{resource}的缓存",
    );
    let note = Said::new(
        "이 데이터를 사용한 조회 결과는 다음 요청 때 다시 읽습니다",
        "このデータを使った取得結果は、次のリクエストで読み直します",
        "Results that use this data are read again with the next request",
        "用到此資料的查詢結果，會在下次請求時重新讀取",
        "用到此数据的查询结果，会在下次请求时重新读取",
    );
    let title = title.with("resource", named(resource));
    let feature = Feature::new(Place::Committed, FeatureKind::Cache, title).note(note);
    let label =
        Said::new("캐시를 사용", "キャッシュを使用", "uses the cache", "使用快取", "使用缓存");
    rules(resource)
        .fold(feature, |feature, rule| feature.link(resource, Some(rule.action), label.clone()))
}

/// Its own names, or the one in the code. In Chinese, a name in other letters has spaces around it.
fn named(resource: Resource) -> Said {
    let labels: &Labels = &resource.def().dsl.labels;
    if !labels.is_empty() {
        return Said::named(labels.clone());
    }
    let name = Said::new("{name}", "{name}", "{name}", " {name} ", " {name} ");
    name.with("name", resource.short_name().to_string())
}

/// `5 minutes`
fn time(seconds: u64) -> Said {
    let (number, [ko, ja, one, many, zh_tw, zh_cn]) = match seconds {
        _ if seconds.is_multiple_of(3600) => {
            (seconds / 3600, ["시간", "時間", "hour", "hours", "小時", "小时"])
        }
        _ if seconds.is_multiple_of(60) => {
            (seconds / 60, ["분", "分間", "minute", "minutes", "分鐘", "分钟"])
        }
        _ => (seconds, ["초", "秒間", "second", "seconds", "秒", "秒"]),
    };
    let en = if number == 1 { one } else { many };
    Said::new(
        &format!("{number}{ko}"),
        &format!("{number}{ja}"),
        &format!("{number} {en}"),
        &format!("{number} {zh_tw}"),
        &format!("{number} {zh_cn}"),
    )
}
