//! Search in texts, also in Korean, Japanese and Chinese.
//!
//! ```
//! use ash::prelude::*;
//! use ash_data::Search;
//!
//! resource! {
//!     pub Dish, domain: Menu, data_layer: Ets, extensions: [Search];
//!     search { fields [:name, :description] }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :name, :string, public?: true
//!         attribute :description, :string, public?: true
//!     }
//!     actions { defaults [:read, create: :*] }
//! }
//! domain! { pub Menu; resources { resource Dish { define :search, action: :search_text, type: :read, args: [:query] } } }
//!
//! # fn main() -> ash::Result<()> {
//! ash::create_input(Dish, map! { name: "김치찌개", description: "Spicy stew" }, ())?;
//! ash::create_input(Dish, map! { name: "Bibimbap", description: "비빔밥" }, ())?;
//! assert_eq!(Menu::search("spicy 김치", (), ())?.len(), 1);
//! assert_eq!(Menu::search("비빔", (), ())?.len(), 1);
//! # Ok(())
//! # }
//! ```

#[cfg(feature = "postgres")]
mod sql;
mod words;

#[cfg(feature = "postgres")]
pub use sql::index_sql;

use ash::Labels;
use ash::describe::{ActionDescription, Feature};
use ash::expr::calc;
use ash::prelude::*;
use ash::resource::preparation::Preparation;
use ash::resource::transformers::Transformer;
use ash::resource::verifiers::Verifier;
use ash::resource::{
    ActionStep, Argument, Extension, Pagination, PreparationDef, ResourceDsl, SectionSpec,
};
use ash::sort::SortOrder;
use ash::types::{ConstraintKind, ConstraintSpec};
use std::any::Any;

/// More is no search any more. In characters.
const LONGEST_QUERY: i64 = 200;

/// The extension for resources with a search. Its section `search` has these options:
///
/// * `fields [:name, :description]`: the texts that are searched. Records with a match in the first ones come first.
/// * `languages [:english]`: configurations of PostgreSQL for the words, `:simple` by default, which takes them as they are.
///   `:english` also finds `running` for `run`.
/// * `partial?`: also finds parts of words, such as `milk` in `milkshake`. `false` by default. Korean, Japanese and
///   Chinese are always found like that.
/// * `action :search_text`: the name of the read action that is added, with the argument `query`.
///
/// For other read actions, there is [`search_by`].
#[derive(Clone, Copy, Debug)]
pub struct Search;
impl Extension for Search {
    fn name(&self) -> Atom {
        atom!("Ash.Data.Search")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let names = || ConstraintKind::WrapList(Box::new(ConstraintKind::Atom));
        vec![
            SectionSpec::new("search")
                .option(option("fields", names(), "The texts that are searched").required())
                .option(
                    option("languages", names(), "Text search configurations of PostgreSQL")
                        .default(Value::list([atom!("simple")])),
                )
                .option(
                    option("partial?", ConstraintKind::Bool, "Find parts of words").default(false),
                )
                .option(
                    option("action", ConstraintKind::Atom, "The read action")
                        .default(atom!("search_text")),
                ),
        ]
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddAction]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&FieldsAreTexts]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        let searches = |step: &ActionStep| match step {
            ActionStep::Preparation(def) => {
                def.preparation.as_any().is_some_and(|preparation| preparation.is::<SearchBy>())
            }
            _ => false,
        };
        let description = ActionDescription::default();
        match (action.steps.iter().any(searches), Settings::of(resource)) {
            (true, Some(settings)) => description.feature(words::feature(resource, &settings)),
            _ => description,
        }
    }
}

/// What is written in the section.
#[derive(Clone, Debug)]
struct Settings {
    fields: Vec<Atom>,
    #[cfg_attr(not(feature = "postgres"), allow(dead_code))]
    languages: Vec<Atom>,
    partial: bool,
    action: Atom,
}
impl Settings {
    fn read(dsl: &ResourceDsl) -> Option<Settings> {
        let section = dsl.section("search")?;
        let names = |name: &str| -> Option<Vec<Atom>> {
            Some(section.option(name)?.as_list()?.iter().filter_map(Value::as_atom).collect())
        };
        Some(Settings {
            fields: names("fields")?,
            languages: names("languages")?,
            partial: section.option("partial?").is_some_and(Value::is_truthy),
            action: section.options.get_atom("action")?,
        })
    }
    fn of(resource: Resource) -> Option<Settings> {
        Settings::read(&resource.def().dsl)
    }
}

/// Only leaves the records that contain all words of the text, the best ones first. Everything stays when there is no word.
///
/// The words are never syntax: quotes, `-`, `%` and the like only stand for themselves. A query that is sorted
/// already keeps its order.
///
/// ```
/// # use ash::prelude::*;
/// # use ash_data::Search;
/// # resource! {
/// #     pub Dish, domain: Menu, data_layer: Ets, extensions: [Search];
/// #     search { fields [:name] }
/// #     attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
/// #     actions { defaults [:read, create: :*] }
/// # }
/// # domain! { pub Menu; resources { resource Dish } }
/// # fn main() -> ash::Result<()> {
/// let stews = ash_data::search::matching(Query::new(Dish), "찌개").limit(10);
/// assert_eq!(ash::read(stews, ())?.len(), 0);
/// # Ok(())
/// # }
/// ```
pub fn matching(query: Query, text: &str) -> Query {
    let Some(settings) = Settings::of(query.resource) else {
        let message = format!("`{}` has no section `search`", query.resource.name());
        return query.add_error(AshError::framework(message));
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return query;
    }
    let Found { filter, ranks } = search(query.resource, &settings, &words);
    let is_sorted = !query.sort.is_empty();
    let query = query.filter(filter);
    if is_sorted {
        return query;
    }
    ranks.into_iter().fold(query, |query, (rank, type_, order)| {
        match calc(rank, Some(type_.into())) {
            Ok(rank) => query.sort((rank, order)),
            Err(error) => query.add_error(error),
        }
    })
}
/// How to find the words, and what to sort by.
struct Found {
    filter: Expr,
    ranks: Vec<(Expr, &'static str, SortOrder)>,
}
fn search(resource: Resource, settings: &Settings, words: &[&str]) -> Found {
    #[cfg(feature = "postgres")]
    if resource.data_layer().name() == ash::data_layer::DataLayer::name(&ash_postgres::Postgres) {
        return sql::search(settings, words);
    }
    let _ = resource;
    in_memory(settings, words)
}
/// Works with every data layer that has filters.
fn in_memory(settings: &Settings, words: &[&str]) -> Found {
    let contains = |field: Atom, text: &str| {
        let lower = Expr::call("string_downcase", vec![Expr::field(field)]);
        Expr::call("contains", vec![lower, text.to_lowercase().into()])
    };
    let is_there = |word: &&str| {
        let fields = settings.fields.iter().map(|field| contains(*field, word));
        fields.reduce(Expr::or).unwrap_or(Expr::value(false))
    };
    let filter = words.iter().map(is_there).reduce(Expr::and).unwrap_or(Expr::value(true));
    let text = words.join(" ");
    // The first fields count more.
    let rank =
        settings.fields.iter().enumerate().rev().fold(Expr::value(0), |rank, (index, field)| {
            let weight = (settings.fields.len() - index) as i64;
            Expr::call("if", vec![contains(*field, &text), Expr::value(weight), rank])
        });
    Found { filter, ranks: vec![(rank, "integer", SortOrder::Desc)] }
}

/// The search as a preparation, for a read action of your own: `prepare search_by(:text)` searches for the argument `text`.
pub fn search_by(argument: impl Into<Atom>) -> SearchBy {
    SearchBy { argument: argument.into() }
}
/// See [`search_by`].
#[derive(Clone, Copy, Debug)]
pub struct SearchBy {
    pub argument: Atom,
}
impl Preparation for SearchBy {
    fn name(&self) -> Atom {
        atom!("Ash.Data.SearchBy")
    }
    fn opts(&self) -> Keyword {
        kw! { argument: self.argument }
    }
    fn features(&self, resource: Resource, _: &Action) -> Vec<Feature> {
        let settings = Settings::of(resource);
        settings.iter().map(|settings| words::feature(resource, settings)).collect()
    }
    fn prepare(&self, query: Query, _: &Context) -> Query {
        match query.get_argument(self.argument).as_text() {
            Some(text) => matching(query, text),
            None => query,
        }
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Early, so that other extensions see the action.
struct AddAction;
impl Transformer for AddAction {
    fn early(&self) -> bool {
        true
    }
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let Some(settings) = Settings::read(dsl) else { return Ok(()) };
        let labels = |texts: [&str; 5]| {
            Labels::new(["ko", "ja", "en", "zh-TW", "zh-CN"].into_iter().zip(texts))
        };
        let mut query = Argument::new("query", "string");
        query.constraints = kw! { max_length: LONGEST_QUERY };
        query.labels =
            labels(["검색어", "検索キーワード", "Search text", "搜尋關鍵字", "搜索关键词"]);
        let action = Action::read(settings.action).tap(|action| {
            action.arguments.push(query);
            action.steps.push(ActionStep::Preparation(PreparationDef::new(search_by("query"))));
            action.transaction = Some(false);
            action.pagination = Some(Pagination {
                required: false,
                offset: true,
                keyset: true,
                ..Default::default()
            });
            action.labels = labels(["검색", "検索", "Search", "搜尋", "搜索"]);
        });
        dsl.push_new(action);
        Ok(())
    }
}

struct FieldsAreTexts;
impl Verifier for FieldsAreTexts {
    fn verify(&self, resource: Resource) -> Result<()> {
        let Some(settings) = Settings::of(resource) else { return Ok(()) };
        let fail =
            |option: &str, message: String| Err(resource.error(&["search", option], message));
        if settings.fields.is_empty() || settings.fields.len() > 4 {
            return fail("fields", "there have to be between one and four fields".to_owned());
        }
        for field in &settings.fields {
            let Some(attribute) = resource.attribute(*field) else {
                return fail("fields", format!("there is no attribute `{field}`"));
            };
            let storage = ash::types::storage_type(&attribute.type_, &attribute.constraints);
            use ash::types::StorageType::{CiString, String};
            if !matches!(storage, String | CiString) {
                return fail("fields", format!("`{field}` is not a text"));
            }
            if attribute.sensitive {
                let message = "is sensitive, and a search would tell what is in it";
                return fail("fields", format!("`{field}` {message}"));
            }
        }
        let is_name = |name: &Atom| {
            name.as_str().chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        match settings.languages.iter().find(|language| !is_name(language)) {
            Some(language) => fail("languages", format!("`{language}` is no configuration")),
            None if settings.languages.is_empty() => {
                fail("languages", "there has to be one, such as `:simple`".to_owned())
            }
            None => Ok(()),
        }
    }
}
