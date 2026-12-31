//! The archive in words, for Ash Studio.

use super::{PURGE, PURGE_EXPIRED, READ_ARCHIVED, RESTORE, Settings};
use crate::names;
use ash::describe::{ActionDescription, Feature, FeatureKind, Place, Said};
use ash::prelude::*;
use ash::resource::ActionType;

pub(super) fn describe(resource: Resource, action: &Action) -> ActionDescription {
    let settings = Settings::of(resource);
    let none = ActionDescription::default();
    let feature = |place, title| Feature::new(place, FeatureKind::Other, title);
    let feature = match (action.name.as_str(), action.type_) {
        (READ_ARCHIVED, ActionType::Read) => feature(
            Place::Logic,
            Said::new(
                "보관된 {resource}만 조회",
                "アーカイブ済みの{resource}だけを取得",
                "Only {resource} records in the archive",
                "只查詢已封存的{resource}",
                "只查询已归档的{resource}",
            )
            .with("resource", names::of_resource(resource)),
        ),
        (RESTORE, ActionType::Update) => {
            let title = Said::new(
                "보관함에서 꺼내 복원",
                "アーカイブから復元",
                "Taken out of the archive",
                "從封存中還原",
                "从归档中恢复",
            );
            let feature = feature(Place::Logic, title);
            match settings.cascade.is_empty() {
                true => feature,
                false => feature.note(
                    Said::new(
                        "함께 보관된 {related}도 복원합니다",
                        "一緒にアーカイブされた{related}も復元します",
                        "{related} that were archived with it come back, too",
                        "一併還原同時封存的{related}",
                        "同时恢复一起归档的{related}",
                    )
                    .with("related", related(resource, &settings)),
                ),
            }
        }
        (PURGE, ActionType::Destroy) => feature(
            Place::Run,
            Said::new(
                "완전히 삭제하며 되돌릴 수 없음",
                "完全に削除され、元に戻せません",
                "Deleted for good",
                "永久刪除，無法復原",
                "永久删除，无法恢复",
            ),
        )
        .note(Said::new(
            "보관함에 있는 항목만 삭제할 수 있습니다",
            "アーカイブ済みのものだけを削除できます",
            "Only works for what is in the archive",
            "只能刪除已封存的資料",
            "只能删除已归档的数据",
        )),
        (PURGE_EXPIRED, ActionType::Action) => {
            let Some(days) = settings.keep_days else { return none };
            let title = Said::new(
                "보관한 지 {days}일이 지난 항목을 완전히 삭제",
                "アーカイブから{days}日を過ぎたものを完全に削除",
                "Deletes for good what was archived over {days} days ago",
                "永久刪除封存超過 {days} 天的資料",
                "永久删除归档超过 {days} 天的数据",
            );
            let feature = feature(Place::Run, title.with("days", days.to_string()));
            feature.link(resource, Some(Atom::new(PURGE)), runs())
        }
        _ if settings.except.contains(&action.name) => return none,
        (_, ActionType::Read) => feature(
            Place::Logic,
            Said::new(
                "보관된 항목은 제외",
                "アーカイブ済みのものは除外",
                "Leaves out what is in the archive",
                "不包含已封存的資料",
                "不包含已归档的数据",
            ),
        ),
        (_, ActionType::Destroy) => {
            let title = Said::new(
                "삭제하지 않고 보관함으로 이동",
                "削除せずにアーカイブへ移動",
                "Goes to the archive instead of being deleted",
                "移至封存，不會真正刪除",
                "移入归档，不会真正删除",
            );
            let feature =
                feature(Place::Logic, title).code(format!("{} = now()", settings.attribute));
            let feature = match settings.cascade.is_empty() {
                true => feature,
                false => feature.note(
                    Said::new(
                        "{related}도 함께 삭제합니다",
                        "{related}も一緒に削除します",
                        "{related} are destroyed with it",
                        "一併刪除{related}",
                        "同时删除{related}",
                    )
                    .with("related", related(resource, &settings)),
                ),
            };
            match resource.action(RESTORE) {
                Some(_) => feature.link(
                    resource,
                    Some(Atom::new(RESTORE)),
                    Said::new("되돌리기", "元に戻す", "brings it back", "復原", "恢复"),
                ),
                None => feature,
            }
        }
        _ => return none,
    };
    none.feature(feature)
}
fn runs() -> Said {
    Said::new("실행", "実行", "runs", "執行", "执行")
}
fn related(resource: Resource, settings: &Settings) -> Said {
    names::all_of(settings.cascade.iter().map(|name| {
        let labels = resource.relationship(*name).map(|relationship| relationship.labels.clone());
        names::said(&labels.unwrap_or_default(), *name)
    }))
}

pub(super) fn notes(resource: Resource) -> Vec<Said> {
    let settings = Settings::of(resource);
    let mut notes = vec![match settings.restore {
        true => Said::new(
            "삭제해도 보관함에 남아 있어 복원할 수 있습니다",
            "削除してもアーカイブに残り、復元できます",
            "Destroyed records stay in the archive, and can be restored",
            "刪除的資料會保留在封存中，可以還原",
            "删除的数据会保留在归档中，可以恢复",
        ),
        false => Said::new(
            "삭제해도 보관함에 남아 있습니다",
            "削除してもアーカイブに残ります",
            "Destroyed records stay in the archive",
            "刪除的資料會保留在封存中",
            "删除的数据会保留在归档中",
        ),
    }];
    if let Some(days) = settings.keep_days {
        let said = Said::new(
            "보관한 지 {days}일이 지나면 완전히 삭제할 수 있습니다",
            "アーカイブから{days}日を過ぎると、完全に削除できます",
            "After {days} days in the archive, they can be deleted for good",
            "封存超過 {days} 天後，可永久刪除",
            "归档超过 {days} 天后，可永久删除",
        );
        notes.push(said.with("days", days.to_string()));
    }
    notes
}
