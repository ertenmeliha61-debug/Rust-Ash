//! Sorting.

mod api;
pub mod runtime;

pub use api::*;

use crate::expr::RefField;
use crate::query::{Aggregate, QueryCalculation};
use crate::{Atom, Map};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortOrder {
    /// `nil` last.
    #[default]
    Asc,
    /// `nil` first.
    Desc,
    AscNilsFirst,
    AscNilsLast,
    DescNilsFirst,
    DescNilsLast,
}
impl SortOrder {
    pub fn is_ascending(&self) -> bool {
        matches!(self, SortOrder::Asc | SortOrder::AscNilsFirst | SortOrder::AscNilsLast)
    }
    pub fn nils_first(&self) -> bool {
        matches!(self, SortOrder::Desc | SortOrder::AscNilsFirst | SortOrder::DescNilsFirst)
    }
    pub fn reverse(&self) -> SortOrder {
        match self {
            SortOrder::Asc => SortOrder::Desc,
            SortOrder::Desc => SortOrder::Asc,
            SortOrder::AscNilsFirst => SortOrder::DescNilsLast,
            SortOrder::AscNilsLast => SortOrder::DescNilsFirst,
            SortOrder::DescNilsFirst => SortOrder::AscNilsLast,
            SortOrder::DescNilsLast => SortOrder::AscNilsFirst,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            SortOrder::Asc => "asc",
            SortOrder::Desc => "desc",
            SortOrder::AscNilsFirst => "asc_nils_first",
            SortOrder::AscNilsLast => "asc_nils_last",
            SortOrder::DescNilsFirst => "desc_nils_first",
            SortOrder::DescNilsLast => "desc_nils_last",
        }
    }
    pub fn parse(text: &str) -> Option<SortOrder> {
        [
            SortOrder::Asc,
            SortOrder::Desc,
            SortOrder::AscNilsFirst,
            SortOrder::AscNilsLast,
            SortOrder::DescNilsFirst,
            SortOrder::DescNilsLast,
        ]
        .into_iter()
        .find(|o| o.as_str() == text)
    }
}

/// A resolved sort: fields with their direction.
pub type Sort = Vec<SortItem>;

#[derive(Clone, Debug, PartialEq)]
pub struct SortItem {
    pub field: RefField,
    pub order: SortOrder,
}

impl SortItem {
    /// The expression of the calculation that is sorted by.
    pub(crate) fn expression(&self) -> Option<crate::Expr> {
        match &self.field {
            RefField::Calculation(calculation) if calculation.module.has_expression() => {
                Some(calculation.module.expression(&calculation.context))
            }
            _ => None,
        }
    }
}

/// A sort as given by the caller, before it is resolved against a resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SortInput(pub Vec<SortInputItem>);

#[derive(Clone, Debug, PartialEq)]
pub struct SortInputItem {
    pub field: SortField,
    pub order: SortOrder,
}
#[derive(Clone, Debug, PartialEq)]
pub enum SortField {
    /// A field name, or a path to a related field (`author.name`), with arguments for
    /// calculations.
    Name {
        path: Vec<Atom>,
        name: Atom,
        args: Option<Map>,
    },
    /// Not interned, for user input: `-title`, `author.name`.
    Input(String),
    Calculation(Arc<QueryCalculation>),
    Aggregate(Arc<Aggregate>),
    /// An expression, sorted by its value.
    Expr(crate::Expr),
}
impl SortField {
    pub fn name(name: impl Into<Atom>) -> Self {
        SortField::Name { path: vec![], name: name.into(), args: None }
    }
    /// The field that a path such as `author.name` leads to.
    fn at_path(path: &str) -> Self {
        let mut path: Vec<Atom> =
            path.split('.').filter(|part| !part.is_empty()).map(Atom::new).collect();
        let name = path.pop().unwrap_or_else(|| Atom::new(""));
        SortField::Name { path, name, args: None }
    }
}

/// `"title"` sorts ascending; `"-title"`, `"+title"`, `"++title"` and `"--title"` work like in
/// `Ash.Sort.parse_input/2`: descending, ascending with nils first and so on.
impl From<&str> for SortInputItem {
    fn from(text: &str) -> Self {
        let (path, order) = parse_prefix(text);
        SortInputItem { field: SortField::at_path(path), order }
    }
}
/// Splits the direction prefix off of a sort string.
pub fn parse_prefix(text: &str) -> (&str, SortOrder) {
    if let Some(rest) = text.strip_prefix("++") {
        (rest, SortOrder::AscNilsFirst)
    } else if let Some(rest) = text.strip_prefix("--") {
        (rest, SortOrder::DescNilsLast)
    } else if let Some(rest) = text.strip_prefix('+') {
        (rest, SortOrder::Asc)
    } else if let Some(rest) = text.strip_prefix('-') {
        (rest, SortOrder::Desc)
    } else {
        (text, SortOrder::Asc)
    }
}
impl From<Atom> for SortInputItem {
    fn from(name: Atom) -> Self {
        SortInputItem { field: SortField::name(name), order: SortOrder::Asc }
    }
}
impl From<(&str, SortOrder)> for SortInputItem {
    fn from((name, order): (&str, SortOrder)) -> Self {
        SortInputItem { order, ..SortInputItem::from(name) }
    }
}
impl From<(Atom, SortOrder)> for SortInputItem {
    fn from((name, order): (Atom, SortOrder)) -> Self {
        SortInputItem { order, ..SortInputItem::from(name) }
    }
}
/// A calculation with arguments: `("full_name", map!{separator: " "}, SortOrder::Asc)`.
impl From<(&str, Map, SortOrder)> for SortInputItem {
    fn from((name, args, order): (&str, Map, SortOrder)) -> Self {
        SortInputItem {
            field: SortField::Name { path: vec![], name: Atom::new(name), args: Some(args) },
            order,
        }
    }
}
impl From<(crate::Expr, SortOrder)> for SortInputItem {
    fn from((expr, order): (crate::Expr, SortOrder)) -> Self {
        SortInputItem { field: SortField::Expr(expr), order }
    }
}
impl From<(QueryCalculation, SortOrder)> for SortInputItem {
    fn from((calculation, order): (QueryCalculation, SortOrder)) -> Self {
        SortInputItem { field: SortField::Calculation(Arc::new(calculation)), order }
    }
}
impl From<(Aggregate, SortOrder)> for SortInputItem {
    fn from((aggregate, order): (Aggregate, SortOrder)) -> Self {
        SortInputItem { field: SortField::Aggregate(Arc::new(aggregate)), order }
    }
}
impl From<&SortItem> for SortInputItem {
    fn from(item: &SortItem) -> Self {
        let field = match &item.field {
            RefField::Name(name) => SortField::name(*name),
            RefField::Attribute(attribute) => SortField::name(attribute.name),
            RefField::Calculation(calculation) => SortField::Calculation(calculation.clone()),
            RefField::Aggregate(aggregate) => SortField::Aggregate(aggregate.clone()),
        };
        SortInputItem { field, order: item.order }
    }
}
/// One or more fields, separated by commas: `-title,author.name`.
impl From<&str> for SortInput {
    fn from(text: &str) -> Self {
        SortInput(text.split(',').filter(|field| !field.is_empty()).map(Into::into).collect())
    }
}
macro_rules! from_item {
    ($($item:ty),* $(,)?) => {$(
        impl From<$item> for SortInput {
            fn from(item: $item) -> Self {
                SortInput(vec![item.into()])
            }
        }
    )*};
}
from_item!(
    SortInputItem,
    Atom,
    (&str, SortOrder),
    (Atom, SortOrder),
    (&str, Map, SortOrder),
    (crate::Expr, SortOrder),
    (QueryCalculation, SortOrder),
    (Aggregate, SortOrder),
    &SortItem,
);
impl<T: Into<SortInputItem>, const N: usize> From<[T; N]> for SortInput {
    fn from(items: [T; N]) -> Self {
        SortInput(items.into_iter().map(Into::into).collect())
    }
}
impl<T: Into<SortInputItem>> From<Vec<T>> for SortInput {
    fn from(items: Vec<T>) -> Self {
        SortInput(items.into_iter().map(Into::into).collect())
    }
}
/// A sort that comes from a user: a comma separated list such as `-title,author.name`, or a list of
/// fields, which can have a direction and arguments.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UntrustedSort(pub SortInput);
impl From<SortInput> for UntrustedSort {
    fn from(sort: SortInput) -> Self {
        UntrustedSort(sort)
    }
}
impl From<&str> for UntrustedSort {
    fn from(text: &str) -> Self {
        let fields = text.split(',').filter(|_| !text.is_empty());
        let item = |field: &str| SortInputItem {
            field: SortField::Input(field.to_owned()),
            order: SortOrder::Asc,
        };
        UntrustedSort(SortInput(fields.map(item).collect()))
    }
}
impl From<&String> for UntrustedSort {
    fn from(text: &String) -> Self {
        text.as_str().into()
    }
}
impl From<String> for UntrustedSort {
    fn from(text: String) -> Self {
        text.as_str().into()
    }
}
impl<T: Into<SortInputItem>, const N: usize> From<[T; N]> for UntrustedSort {
    fn from(items: [T; N]) -> Self {
        UntrustedSort(items.into())
    }
}
impl<T: Into<SortInputItem>> From<Vec<T>> for UntrustedSort {
    fn from(items: Vec<T>) -> Self {
        UntrustedSort(items.into())
    }
}
impl From<&Sort> for SortInput {
    fn from(sort: &Sort) -> Self {
        SortInput(sort.iter().map(Into::into).collect())
    }
}
