//! Filters: parsing of filter statements, resolving of references, and transformations.
//!
//! A [`Filter`] is built from an expression ([`expr!`](crate::expr!)), or from maps and keyword
//! lists such as `%{title: %{eq: "x"}, or: [..]}`. Use [`Filter::parse_input`] for statements that
//! come from users: it only lets them use what is public.

mod api;
pub mod authorization;
mod boolean;
pub mod functions;
mod hydrate;
mod inspect;
pub(crate) use inspect::redact as redact_filter;
mod names;
pub mod other_data_layers;
pub mod parse;
pub mod predicate;
mod refs;
pub mod runtime;
mod statement;
pub mod unstable;

pub use api::*;
pub use boolean::{combine, find, negate, optimized};
pub use hydrate::hydrate_refs;
pub use parse::{FilterInput, HydrateContext, InputName, RefTransformer};
pub use refs::*;

pub(crate) use boolean::{Step, in_or_eq, visit};
pub(crate) use hydrate::expand_through_path;
/// The parts of expressions that were not resolved yet.
pub(crate) mod parts {
    pub(crate) use super::hydrate::{is_function, keyword_items, name_of, path_of, resource_of};
}
pub(crate) use names::as_type;

use crate::{Expr, Resource};

/// A filter on a resource: an expression with resolved references.
#[derive(Clone, PartialEq)]
pub struct Filter {
    pub resource: Resource,
    /// `None` matches everything.
    pub expression: Option<Expr>,
}
