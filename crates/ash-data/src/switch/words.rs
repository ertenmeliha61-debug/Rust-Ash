//! Switches in words, for Ash Studio.

use super::REFUSED;
use ash::Atom;
use ash::describe::{Feature, FeatureKind, Place, Said};

pub(super) fn feature(name: Atom) -> Feature {
    let title = Said::new(
        "{name} 기능이 켜진 사용자만 가능",
        "{name} が有効なユーザーのみ",
        "Only for those who have {name}",
        "僅限已開啟 {name} 的使用者",
        "仅限已开启 {name} 的用户",
    );
    Feature::new(Place::Logic, FeatureKind::Switch, title.with("name", name.as_str()))
        .code(format!("switch_on(:{name})"))
        .refuses(422, "invalid", REFUSED)
}
