//! The input of filters: statements, and how names in them are resolved.

use super::Filter;
use crate::{Atom, Expr, Keyword, Map, Record, Resource, Value};
use std::sync::Arc;

/// Any form of filter statement.
#[derive(Clone, Debug)]
pub enum FilterInput {
    Expr(Expr),
    /// `%{title: %{eq: "x"}, or: [..]}`
    Map(Map),
    Keyword(Keyword),
    Filter(Filter),
    /// All of them.
    List(Vec<FilterInput>),
}
impl From<Expr> for FilterInput {
    fn from(value: Expr) -> Self {
        FilterInput::Expr(value)
    }
}
impl From<Map> for FilterInput {
    fn from(value: Map) -> Self {
        FilterInput::Map(value)
    }
}
impl From<Keyword> for FilterInput {
    fn from(value: Keyword) -> Self {
        FilterInput::Keyword(value)
    }
}
impl From<Filter> for FilterInput {
    fn from(value: Filter) -> Self {
        FilterInput::Filter(value)
    }
}
impl From<Value> for FilterInput {
    fn from(value: Value) -> Self {
        match value {
            Value::Map(map) => FilterInput::Map(std::sync::Arc::unwrap_or_clone(map)),
            Value::Keyword(kw) => FilterInput::Keyword(std::sync::Arc::unwrap_or_clone(kw)),
            Value::List(items) => {
                // Lists in it stay values, which are statements as well.
                let item = |item: &Value| match item {
                    Value::List(_) => FilterInput::Expr(Expr::Value(item.clone())),
                    item => FilterInput::from(item.clone()),
                };
                FilterInput::List(items.iter().map(item).collect())
            }
            other => FilterInput::Expr(Expr::value(other)),
        }
    }
}

/// Translates names of fields in filter input, such as `firstName`, to the ones of the resource.
/// Return `None` to use the name as it is.
pub type RefTransformer = Arc<dyn Fn(Resource, InputName<'_>) -> Option<Atom> + Send + Sync>;
/// A name in filter input that a [`RefTransformer`] can translate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputName<'a> {
    Field(&'a str),
    CalculationArgument { calculation: Atom, argument: &'a str },
}

/// How names are resolved.
#[derive(Clone, Default)]
pub struct HydrateContext {
    pub resource: Option<Resource>,
    /// The resource that `Ref`s without a path start from; differs from `resource` inside of
    /// `exists`.
    pub root_resource: Option<Resource>,
    /// The resources of the enclosing scopes that `parent(..)` refers to, innermost first.
    pub parent_stack: Vec<Resource>,
    /// For user input: only allow public fields and functions, and mark refs as input, so that
    /// field policies and the policies of related resources apply to them.
    pub public: bool,
    /// The expression is evaluated in memory right away.
    pub eval: bool,
    /// The first of the parts of a combination query.
    pub first_combination: Option<Box<crate::query::Combination>>,
    /// The data layer that has to support the filter. Defaults to the one of the resource.
    pub data_layer: Option<&'static dyn crate::data_layer::DataLayer>,
    /// The context of the query or changeset, for calculations in the expression.
    pub source_context: Option<Map>,
    /// Who the calculations in the expression run for, when that is known already. Some build their
    /// expression from it.
    pub calculation_context: Option<crate::Context>,
    /// The values that `upsert_conflict(field)` refers to.
    pub conflicting_upsert_values: Option<Record>,
    pub ref_transformer: Option<RefTransformer>,
}
impl HydrateContext {
    pub fn new(resource: Resource) -> Self {
        HydrateContext {
            resource: Some(resource),
            root_resource: Some(resource),
            ..Default::default()
        }
    }
    pub fn with_parent_stack(mut self, parent_stack: Vec<Resource>) -> Self {
        self.parent_stack = parent_stack;
        self
    }
}
