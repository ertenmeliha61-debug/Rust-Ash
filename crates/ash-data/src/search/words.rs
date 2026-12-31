//! The search in words, for Ash Studio.

use super::Settings;
use crate::names;
use ash::Resource;
use ash::describe::{Feature, FeatureKind, Place, Said};

pub(super) fn feature(resource: Resource, settings: &Settings) -> Feature {
    let title = Said::new(
        "{fields}에서 검색",
        "{fields}から検索",
        "Searches {fields}",
        "搜尋{fields}",
        "搜索{fields}",
    );
    let fields = settings.fields.iter().map(|field| names::of_field(resource, *field));
    let feature = Feature::new(
        Place::Logic,
        FeatureKind::Search,
        title.with("fields", names::all_of(fields)),
    )
    .note(Said::new(
        "모든 단어가 들어 있는 항목만 찾고, 잘 맞는 순서로 보여줍니다",
        "すべての単語を含むものだけを、関連度の高い順に表示します",
        "Finds what contains all of the words, the best matches first",
        "只列出包含所有字詞的項目，並依相關程度排序",
        "只列出包含所有词语的项目，并按相关程度排序",
    ));
    let feature = match settings.fields.len() {
        1 => feature,
        _ => feature.note(
            Said::new(
                "{first}에 있는 단어를 더 중요하게 봅니다",
                "{first}に含まれる単語を優先します",
                "Matches in {first} count more",
                "{first}中的字詞權重較高",
                "{first}中的词语权重更高",
            )
            .with("first", names::of_field(resource, settings.fields[0])),
        ),
    };
    match settings.partial {
        true => feature,
        false => feature.note(Said::new(
            "한국어·일본어·중국어는 단어의 일부만 입력해도 찾습니다",
            "日本語・韓国語・中国語は単語の一部でも見つかります",
            "In Korean, Japanese and Chinese, a part of a word is enough",
            "中文、日文、韓文只需輸入部分字詞即可找到",
            "中文、日文、韩文只需输入部分词语即可找到",
        )),
    }
}
