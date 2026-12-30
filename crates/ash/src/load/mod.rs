//! Load statements: which relationships, calculations, aggregates and attributes to load.
//!
//! ```
//! use ash::prelude::*;
//!
//! LoadStatement::from(["author", "comment_count"]);
//! load![author, comments: [author: [name]], full_name: { separator: "-" }];
//! ```

mod api;

pub use api::*;

use crate::page::PageOpts;
use crate::process::with_stack;
use crate::query::{Aggregate, Query, QueryCalculation};
use crate::{Atom, Map, Resource};
use std::fmt;

/// A list of things to load.
#[derive(Default)]
pub struct LoadStatement(pub Vec<LoadItem>);
// Statements contain others, to any depth.
impl Clone for LoadStatement {
    fn clone(&self) -> Self {
        match self.is_empty() {
            true => LoadStatement::new(),
            false => with_stack(|| LoadStatement(self.0.clone())),
        }
    }
}
impl fmt::Debug for LoadStatement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        with_stack(|| f.debug_tuple("LoadStatement").field(&self.0).finish())
    }
}

/// One thing to load.
#[derive(Clone, Debug)]
pub enum LoadItem {
    /// A field with everything that can be said about how to load it.
    Field {
        name: Atom,
        /// Calculation arguments.
        args: Option<Map>,
        /// What to load on the related records or on the value.
        nested: LoadStatement,
        /// The query for a relationship.
        query: Option<Box<Query>>,
        /// Store the calculation or aggregate under another name in `record.calculations`.
        as_: Option<Atom>,
        page: Option<PageOpts>,
    },
    /// Only the attributes of the resource (`:*`).
    All,
    Calculation(Box<QueryCalculation>, LoadStatement),
    Aggregate(Box<Aggregate>),
}
impl LoadItem {
    pub fn field(name: impl Into<Atom>) -> Self {
        LoadItem::Field {
            name: name.into(),
            args: None,
            nested: LoadStatement::default(),
            query: None,
            as_: None,
            page: None,
        }
    }
    pub fn name(&self) -> Option<Atom> {
        match self {
            LoadItem::Field { name, .. } => Some(*name),
            LoadItem::All => None,
            LoadItem::Calculation(calculation, _) => calculation.name.as_atom(),
            LoadItem::Aggregate(aggregate) => aggregate.name.as_atom(),
        }
    }
}
impl PartialEq for LoadItem {
    fn eq(&self, other: &Self) -> bool {
        format!("{self:?}") == format!("{other:?}")
    }
}
impl PartialEq for LoadStatement {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl LoadStatement {
    pub fn new() -> Self {
        LoadStatement(vec![])
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn push(&mut self, item: impl Into<LoadItem>) -> &mut Self {
        self.0.push(item.into());
        self
    }
    /// Appends the items of `other` without looking for duplicates.
    pub fn extend(&mut self, other: LoadStatement) -> &mut Self {
        self.0.extend(other.0);
        self
    }
    pub fn iter(&self) -> std::slice::Iter<'_, LoadItem> {
        self.0.iter()
    }
    /// The names at the top level.
    pub fn names(&self) -> Vec<Atom> {
        self.0.iter().filter_map(LoadItem::name).collect()
    }
    /// Loads `path` one relationship after the other, and `leaf` at its end.
    pub fn at_path(path: &[Atom], leaf: LoadStatement) -> LoadStatement {
        path.iter().rev().fold(leaf, |nested, name| LoadStatement(vec![(*name, nested).into()]))
    }
}
/// The options of [`crate::types::Type::loaded`].
#[derive(Clone, Copy, Debug, Default)]
pub struct LoadedOpts {
    pub strict: bool,
    /// How to combine the results for lists: all by default, any when set.
    pub any: bool,
    /// What to answer when it can not be known, for example for loads below a `nil` value.
    pub unknown: bool,
    pub resource: Option<Resource>,
    /// The path is written like a load statement: members of unions are named by their type,
    /// instead of being found under `value`.
    pub request: bool,
}

impl From<&str> for LoadItem {
    fn from(name: &str) -> Self {
        LoadItem::field(name)
    }
}
impl From<Atom> for LoadItem {
    fn from(name: Atom) -> Self {
        LoadItem::field(name)
    }
}
impl From<&Atom> for LoadItem {
    fn from(name: &Atom) -> Self {
        LoadItem::field(*name)
    }
}
impl From<QueryCalculation> for LoadItem {
    fn from(calculation: QueryCalculation) -> Self {
        LoadItem::Calculation(Box::new(calculation), LoadStatement::default())
    }
}
impl From<Aggregate> for LoadItem {
    fn from(aggregate: Aggregate) -> Self {
        LoadItem::Aggregate(Box::new(aggregate))
    }
}
fn field_with(
    name: Atom,
    args: Option<Map>,
    nested: LoadStatement,
    query: Option<Box<Query>>,
) -> LoadItem {
    LoadItem::Field { name, args, nested, query, as_: None, page: None }
}
macro_rules! named {
    ($($t:ty => |$name:ident, $v:ident| $e:expr),* $(,)?) => {$(
        impl From<(&str, $t)> for LoadItem {
            fn from((name, value): (&str, $t)) -> Self {
                LoadItem::from((Atom::new(name), value))
            }
        }
        impl From<(Atom, $t)> for LoadItem {
            fn from(($name, $v): (Atom, $t)) -> Self { $e }
        }
    )*};
}
named! {
    LoadStatement => |name, nested| field_with(name, None, nested, None),
    Map => |name, args| field_with(name, Some(args), LoadStatement::default(), None),
    Query => |name, query| field_with(name, None, LoadStatement::default(), Some(Box::new(query))),
    (Map, LoadStatement) => |name, value| field_with(name, Some(value.0), value.1, None),
}
impl<const N: usize> From<(&str, [&str; N])> for LoadItem {
    fn from((name, nested): (&str, [&str; N])) -> Self {
        LoadItem::from((name, LoadStatement::from(nested)))
    }
}
impl From<(&str, &str)> for LoadItem {
    fn from((name, nested): (&str, &str)) -> Self {
        LoadItem::from((name, LoadStatement::from(nested)))
    }
}
impl<T: Into<LoadItem>> From<T> for LoadStatement {
    fn from(item: T) -> Self {
        LoadStatement(vec![item.into()])
    }
}
/// Loads nothing.
impl From<()> for LoadStatement {
    fn from(_: ()) -> Self {
        LoadStatement::new()
    }
}
impl<T: Into<LoadItem>, const N: usize> From<[T; N]> for LoadStatement {
    fn from(items: [T; N]) -> Self {
        LoadStatement(items.into_iter().map(Into::into).collect())
    }
}
impl<T: Into<LoadItem>> From<Vec<T>> for LoadStatement {
    fn from(items: Vec<T>) -> Self {
        LoadStatement(items.into_iter().map(Into::into).collect())
    }
}
impl<T: Into<LoadItem> + Clone> From<&[T]> for LoadStatement {
    fn from(items: &[T]) -> Self {
        LoadStatement(items.iter().cloned().map(Into::into).collect())
    }
}
impl IntoIterator for LoadStatement {
    type Item = LoadItem;
    type IntoIter = std::vec::IntoIter<LoadItem>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
