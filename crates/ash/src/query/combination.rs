//! Combination queries: unions, intersections and differences of queries.

use super::QueryCalculation;
use crate::sort::SortInput;
use crate::{Atom, Expr};
use indexmap::IndexMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CombinationType {
    /// The first part.
    Base,
    Union,
    UnionAll,
    Except,
    Intersect,
}
impl CombinationType {
    pub fn as_str(&self) -> &'static str {
        match self {
            CombinationType::Base => "base",
            CombinationType::Union => "union",
            CombinationType::UnionAll => "union_all",
            CombinationType::Except => "except",
            CombinationType::Intersect => "intersect",
        }
    }
}

/// One part of a combination query.
#[derive(Clone)]
pub struct Combination {
    pub type_: CombinationType,
    pub filter: Option<Expr>,
    pub sort: Option<SortInput>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub select: Option<Vec<Atom>>,
    /// Must be the same names in every part. Refer to them with `^combinations(:name)`.
    pub calculations: IndexMap<Atom, QueryCalculation>,
}
impl Combination {
    pub fn new(type_: CombinationType) -> Self {
        Combination {
            type_,
            filter: None,
            sort: None,
            limit: None,
            offset: None,
            select: None,
            calculations: IndexMap::new(),
        }
    }
    pub fn base() -> Self {
        Combination::new(CombinationType::Base)
    }
    pub fn union() -> Self {
        Combination::new(CombinationType::Union)
    }
    pub fn union_all() -> Self {
        Combination::new(CombinationType::UnionAll)
    }
    pub fn except() -> Self {
        Combination::new(CombinationType::Except)
    }
    pub fn intersect() -> Self {
        Combination::new(CombinationType::Intersect)
    }
    pub fn filter(mut self, filter: Expr) -> Self {
        self.filter = Some(filter);
        self
    }
    pub fn sort(mut self, sort: impl Into<SortInput>) -> Self {
        self.sort = Some(sort.into());
        self
    }
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }
    pub fn offset(mut self, offset: usize) -> Self {
        self.offset = Some(offset);
        self
    }
    pub fn select(mut self, select: &[&str]) -> Self {
        self.select = Some(select.iter().map(|s| Atom::new(s)).collect());
        self
    }
    pub fn calculate(mut self, name: &str, calculation: QueryCalculation) -> Self {
        self.calculations.insert(Atom::new(name), calculation);
        self
    }
}
