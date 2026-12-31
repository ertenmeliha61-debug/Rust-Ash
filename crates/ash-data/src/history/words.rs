//! The history in words, for Ash Studio.

use super::ignored;
use crate::names;
use ash::describe::{Feature, FeatureKind, Place, Said};
use ash::prelude::*;

pub(super) fn feature(resource: Resource, _: &Action) -> Feature {
    let title = Said::new(
        "누가 무엇을 바꿨는지 이력에 기록",
        "誰が何を変更したかを履歴に記録",
        "Keeps who changed what in the history",
        "將操作者與變更內容寫入變更紀錄",
        "将操作者和变更内容写入变更记录",
    );
    let feature = Feature::new(Place::After, FeatureKind::History, title).note(Said::new(
        "같은 트랜잭션에서 기록하므로, 액션이 실패하면 이력도 남지 않습니다",
        "同じトランザクションで記録するため、失敗した場合は履歴も残りません",
        "Written in the same transaction, so nothing is kept when the action fails",
        "在同一個交易中寫入，動作失敗時不會留下紀錄",
        "在同一事务中写入，操作失败时不会留下记录",
    ));
    let of = |fields: Vec<Atom>| {
        names::all_of(fields.into_iter().map(|field| names::of_field(resource, field)))
    };
    let ignored = ignored(resource);
    let sensitive = resource.attributes().iter().filter(|attribute| attribute.sensitive);
    let hidden: Vec<Atom> =
        sensitive.map(|attribute| attribute.name).filter(|name| !ignored.contains(name)).collect();
    let feature = match hidden.is_empty() {
        true => feature,
        false => feature.note(
            Said::new(
                "{fields}: 바뀐 사실만 기록하고 값은 남기지 않습니다",
                "{fields}：変更の事実だけを記録し、値は残しません",
                "{fields}: only the fact that it has changed, not the value",
                "{fields}：只記錄已變更，不保留內容",
                "{fields}：只记录已变更，不保留内容",
            )
            .with("fields", of(hidden)),
        ),
    };
    match ignored.is_empty() {
        true => feature,
        false => feature.note(
            Said::new(
                "{fields}: 기록하지 않습니다",
                "{fields}：記録しません",
                "{fields}: left out",
                "{fields}：不記錄",
                "{fields}：不记录",
            )
            .with("fields", of(ignored)),
        ),
    }
}
pub(super) fn note() -> Said {
    Said::new(
        "모든 변경 사항이 이력에 남습니다",
        "すべての変更が履歴に残ります",
        "Every change is kept in the history",
        "所有變更都會留下紀錄",
        "所有变更都会留下记录",
    )
}
