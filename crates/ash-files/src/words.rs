//! What happens with files, in words for Ash Studio.

use crate::change::StoreFile;
use crate::kind::size_text;
use ash::describe::{Feature, FeatureKind, Place, Said};
use ash::resource::{Action, ActionType};
use ash::{Atom, Labels, Resource};

/// `png, jpeg or pdf`
pub(crate) fn types(types: &[String]) -> Said {
    let names: Vec<&str> = types.iter().map(|type_| short(type_)).collect();
    let Some((last, rest)) = names.split_last().filter(|(_, rest)| !rest.is_empty()) else {
        let name = Said::new("{name}", "{name}", "{name}", "{name}", "{name}");
        return name.with("name", names.concat());
    };
    let both = Said::new(
        "{rest} 또는 {last}",
        "{rest} または {last}",
        "{rest} or {last}",
        "{rest} 或 {last}",
        "{rest} 或 {last}",
    );
    both.with("rest", rest.join(", ")).with("last", *last)
}
/// `image/png` is `png`.
fn short(type_: &str) -> &str {
    let office = "application/vnd.openxmlformats-officedocument.";
    match type_.strip_prefix(office).and_then(|rest| rest.split('.').next()) {
        Some("wordprocessingml") => return "docx",
        Some("spreadsheetml") => return "xlsx",
        Some("presentationml") => return "pptx",
        _ => {}
    }
    let name = type_.split_once('/').map_or(type_, |(_, name)| name);
    if name.len() > 12 { type_ } else { name }
}

/// What an attribute is called.
fn noun(resource: Resource, attribute: Atom) -> Said {
    let labels = resource.attribute(attribute).map(|attribute| attribute.labels.clone());
    match labels.filter(|labels| !labels.is_empty()) {
        Some(labels) => Said::named(labels),
        None => {
            let name = attribute.as_str();
            Said::new("{name}", "{name}", "{name}", " {name} ", " {name} ").with("name", name)
        }
    }
}

pub(crate) fn stores(store: &StoreFile, resource: Resource) -> Feature {
    let size = size_text(store.max_size);
    let title = match store.types.is_empty() {
        true => Said::new(
            "{what} 저장 (최대 {size})",
            "{what}を保存 (最大 {size})",
            "Stores {what} (at most {size})",
            "儲存{what}（最大 {size}）",
            "保存{what}（最大 {size}）",
        ),
        false => Said::new(
            "{what} 저장 ({types}, 최대 {size})",
            "{what}を保存 ({types}、最大 {size})",
            "Stores {what} ({types}, at most {size})",
            "儲存{what}（{types}，最大 {size}）",
            "保存{what}（{types}，最大 {size}）",
        )
        .with("types", types(&store.types)),
    };
    let refused = |message: String| {
        Said::new(
            "거절: 422 “{message}”",
            "拒否: 422 “{message}”",
            "Refused: 422 “{message}”",
            "拒絕：422「{message}」",
            "拒绝：422“{message}”",
        )
        .with("message", message)
    };
    let title = title.with("what", noun(resource, store.attribute)).with("size", size);
    let mut feature = Feature::new(Place::Allowed, FeatureKind::File, title).case(
        Said::new(
            "파일이 너무 크면",
            "ファイルが大きすぎる場合",
            "When the file is too large",
            "檔案過大時",
            "文件过大时",
        ),
        refused(store.too_large()),
    );
    if !store.types.is_empty() {
        let wrong = Said::new(
            "파일 내용이 다른 형식이면",
            "ファイルの中身が別の形式の場合",
            "When the content is of another type",
            "檔案內容是其他格式時",
            "文件内容是其他格式时",
        );
        feature = feature.case(wrong, refused(store.wrong_type()));
    }
    let failing = Said::new(
        "동작이 실패하면",
        "アクションが失敗した場合",
        "When the action fails",
        "動作失敗時",
        "操作失败时",
    );
    let removed = Said::new(
        "저장한 파일을 다시 삭제합니다",
        "保存したファイルを削除します",
        "The file is removed again",
        "會刪除剛儲存的檔案",
        "会删除刚保存的文件",
    );
    let from = match store.argument == store.attribute {
        true => String::new(),
        false => format!(", from: :{}", store.argument),
    };
    let types = store.types.iter().map(|type_| format!("{type_:?}")).collect::<Vec<_>>().join(", ");
    let types = if types.is_empty() { types } else { format!(", types: [{types}]") };
    let size = store.max_size;
    let code = format!("store_file(:{}{from}, max_size: {size}{types})", store.attribute);
    let message = match store.types.is_empty() {
        true => store.too_large(),
        false => store.wrong_type(),
    };
    feature.case(failing, removed).code(code).refuses(422, "invalid", &message)
}

/// What happens with the old files of the attributes. `None` for actions that can not make any file old.
pub(crate) fn removes(resource: Resource, action: &Action, touched: &[Atom]) -> Option<Feature> {
    let nouns = touched.iter().map(|attribute| noun(resource, *attribute));
    let what = nouns.reduce(|first, second| {
        let both = Said::new(
            "{first}·{second}",
            "{first}・{second}",
            "{first} and {second}",
            "{first}與{second}",
            "{first}与{second}",
        );
        both.with("first", first).with("second", second)
    })?;
    let title = match action.type_ == ActionType::Destroy && !action.soft {
        true => Said::new(
            "{what} 파일 삭제",
            "{what}のファイルを削除",
            "Removes the file of {what}",
            "刪除{what}的檔案",
            "删除{what}的文件",
        ),
        false => Said::new(
            "이전 {what} 파일 삭제",
            "以前の{what}のファイルを削除",
            "Removes the old file of {what}",
            "刪除{what}的舊檔案",
            "删除{what}的旧文件",
        ),
    };
    let feature = Feature::new(Place::Committed, FeatureKind::File, title.with("what", what));
    Some(feature.note(Said::new(
        "변경이 확정된 뒤에만 삭제합니다. 되돌리면 파일은 그대로 남습니다",
        "変更が確定したあとにだけ削除します。取り消された場合、ファイルは残ります",
        "Only once the change is final. After a rollback, the file is still there",
        "變更確定後才會刪除；若復原，檔案仍會保留",
        "更改确定后才会删除；若回滚，文件仍会保留",
    )))
}

/// What the link to a file is called: `Photo link`.
pub(crate) fn link_labels(labels: &Labels) -> Labels {
    let link =
        Said::new("{what} 링크", "{what}のリンク", "{what} link", "{what}連結", "{what}链接");
    let named = labels.iter().filter_map(|(language, text)| {
        let pattern = link.texts.get(language)?;
        Some((language.to_owned(), pattern.replace("{what}", text)))
    });
    Labels::new(named.collect::<Vec<_>>())
}
