//! The expression language of `expr!`.

mod expand;
mod parse;

pub use parse::{from_rust, is_place, number, parse_template, strip_parens};

use crate::util::Name;
use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use syn::Result;
use syn::parse::ParseStream;

/// A parsed expression.
pub enum Node {
    /// A literal, as a `Value` expression.
    Value(TokenStream),
    Nil(Span),
    Bool(bool),
    Atom(Name),
    /// A field, possibly of a related resource.
    Field(Vec<Name>, Name),
    /// A path to a Rust item: a resource, or a type.
    Path(syn::Path),
    Call(Call),
    Op(&'static str, Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Not(Box<Node>),
    Negate(Box<Node>),
    /// `value[key]`
    Index(Box<Node>, Box<Node>),
    List(Vec<Item>),
    Tuple(Vec<Node>),
    Map(Vec<(Node, Node)>),
    If(Box<Node>, Box<Node>, Box<Node>),
    /// Anything from outside of the expression, as an `Expr` expression.
    Pinned(TokenStream),
}
pub enum Item {
    Node(Node),
    Pair(Name, Node),
}
pub struct Call {
    pub path: Vec<Name>,
    pub name: Name,
    pub args: Vec<Node>,
    pub named: Vec<(Name, Node)>,
}

/// The built in functions. Their trailing `key: value` arguments are a single keyword list argument;
/// for everything else they are the arguments of a calculation, or the options of an aggregate.
const FUNCTIONS: &[&str] = &[
    "ago",
    "at",
    "composite_type",
    "contains",
    "count_nils",
    "date_add",
    "datetime_add",
    "error",
    "fragment",
    "from_now",
    "get_path",
    "has",
    "if",
    "intersects",
    "is_distinct_from",
    "is_nil",
    "is_not_distinct_from",
    "lazy",
    "length",
    "now",
    "range_adjacent",
    "range_contains",
    "range_lower",
    "range_overlaps",
    "range_upper",
    "rem",
    "required!",
    "round",
    "start_of_day",
    "string_downcase",
    "string_ends_with",
    "string_join",
    "string_length",
    "string_position",
    "string_split",
    "string_starts_with",
    "string_trim",
    "today",
    "type",
];
/// Inline aggregates, whose first argument can be a resource.
const AGGREGATES: &[&str] =
    &["count", "first", "sum", "list", "max", "min", "avg", "exists", "custom_aggregate"];
/// Templates, which have to be pinned.
pub const TEMPLATES: &[&str] =
    &["actor", "arg", "context", "tenant", "ref", "atomic_ref", "combinations", "previous"];

/// Parses the contents of `expr!(..)` into an expression of type `Expr`.
pub fn expand(input: ParseStream) -> Result<TokenStream> {
    let node: Node = input.parse()?;
    Ok(node.to_token_stream())
}
