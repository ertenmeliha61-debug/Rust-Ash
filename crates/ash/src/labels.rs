//! What fields and actions are called, in the languages of the people who see them.

use crate::{Keyword, Value};
use std::collections::BTreeMap;

/// The names of a field or an action for people, by language: `{"en": "Price", "ko": "가격"}`.
///
/// In [`resource!`](crate::resource!) they are the option `labels` of actions, attributes, arguments,
/// relationships, calculations, aggregates and the fields of typed structs, and also of the resource itself. In
/// [`domain!`](crate::domain!) it is an option of the domain. They change nothing about what any of these does.
/// APIs tell clients about them, so that menus, forms and tables do not need to invent names of their own.
///
/// ```
/// use ash::prelude::*;
///
/// resource! {
///     pub Product, domain: Shop, data_layer: Ets;
///     attributes {
///         uuid_primary_key :id
///         attribute :price, :decimal, public?: true,
///             labels: [ko: "가격", ja: "価格", en: "Price", zh_TW: "價格", zh_CN: "价格"]
///     }
///     relationships { belongs_to :category, Category, labels: [ko: "분류", en: "Category"] }
///     actions {
///         defaults [:read]
///         create :add, labels: [ko: "상품 등록", en: "Add product"] { accept [:price] }
///     }
/// }
/// resource! {
///     pub Category, domain: Shop, data_layer: Ets;
///     attributes { uuid_primary_key :id }
/// }
/// domain! { pub Shop; resources { resource Product  resource Category } }
///
/// let label = |name: &str| Product::resource().attribute(name).unwrap().labels.get("ko");
/// assert_eq!(label("price"), Some("가격"));
/// // The attribute of a relationship is called like it.
/// assert_eq!(label("category_id"), Some("분류 ID"));
/// // Nobody has to write what an `id` is called. APIs use this, the definition stays as it is.
/// assert_eq!(label("id"), None);
/// let id = &Product::resource().attribute("id").unwrap().labels;
/// assert_eq!(id.or_usual("id").get("ko"), Some("ID"));
///
/// let labels = |name: &str| &Product::resource().action(name).unwrap().labels;
/// assert_eq!(labels("add").get("en"), Some("Add product"));
/// assert_eq!(labels("read").or_usual_action("read").get("ko"), Some("조회"));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Labels(BTreeMap<String, String>);

impl Labels {
    /// Languages are written as in `lang` of HTML. `zh_TW` is the same as `zh-TW`, because an atom can not have
    /// a `-` without quotes.
    pub fn new<L: Into<String>, T: Into<String>>(
        labels: impl IntoIterator<Item = (L, T)>,
    ) -> Labels {
        let labels = labels.into_iter();
        Labels(labels.map(|(name, text)| (name.into().replace('_', "-"), text.into())).collect())
    }
    /// From the option `labels` of the `fields` of a map.
    pub fn from_keyword(labels: &Keyword) -> Labels {
        let texts = labels.iter().filter_map(|(name, text)| Some((name.as_str(), text.as_str()?)));
        Labels::new(texts)
    }
    pub(crate) fn to_keyword(&self) -> Keyword {
        self.iter().map(|(language, text)| (language, Value::from(text))).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The name in a language, which is `zh-TW` and not only `zh`.
    pub fn get(&self, language: &str) -> Option<&str> {
        self.0.get(language).map(String::as_str)
    }
    /// `{"en": "Price", "ko": "가격"}`
    pub fn to_json(&self) -> serde_json::Value {
        self.iter()
            .map(|(language, text)| (language.to_owned(), serde_json::Value::from(text)))
            .collect()
    }
    /// All languages with the names, sorted by language.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(language, text)| (language.as_str(), text.as_str()))
    }

    /// The key that refers to something with these names: `고객` becomes `고객 ID`.
    pub(crate) fn of_key(&self) -> Labels {
        Labels(
            self.0
                .iter()
                .map(|(language, text)| (language.clone(), format!("{text} ID")))
                .collect(),
        )
    }
    /// These names, or when there are none, those that a field with this name usually has: `id`, `inserted_at`,
    /// `created_at` and `updated_at` mean the same everywhere.
    pub fn or_usual(&self, name: &str) -> Labels {
        if self.is_empty() { Labels::usual(name) } else { self.clone() }
    }
    /// The same for an action, when it is called like its type: `create`, `read`, `update` and `destroy` or
    /// `delete`. Those that `defaults` makes have these names.
    pub fn or_usual_action(&self, name: &str) -> Labels {
        if !self.is_empty() {
            return self.clone();
        }
        Labels::in_all(match name {
            "create" => ["생성", "作成", "Create", "新增", "新建"],
            "read" => ["조회", "取得", "Read", "查詢", "查询"],
            "update" => ["수정", "更新", "Update", "更新", "更新"],
            "destroy" | "delete" => ["삭제", "削除", "Delete", "刪除", "删除"],
            _ => return Labels::default(),
        })
    }
    fn usual(name: &str) -> Labels {
        Labels::in_all(match name {
            "id" => ["ID"; 5],
            "inserted_at" | "created_at" => {
                ["생성 일시", "作成日時", "Created at", "建立時間", "创建时间"]
            }
            "updated_at" => ["수정 일시", "更新日時", "Updated at", "更新時間", "更新时间"],
            _ => return Labels::default(),
        })
    }
    fn in_all(texts: [&str; 5]) -> Labels {
        Labels::new(["ko", "ja", "en", "zh-TW", "zh-CN"].into_iter().zip(texts))
    }
}
