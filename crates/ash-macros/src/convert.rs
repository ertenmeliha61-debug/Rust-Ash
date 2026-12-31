//! Conversions of the values of options into Rust expressions of the type of the field.

use crate::builtins::Kind;
use crate::expr;
use crate::term::{self, Item, Scope, Term, path_is_camel};
use crate::util::at;
use crate::util::{self, Name, domain_ref, peek_key, resource_ref};
use proc_macro2::TokenStream;
use quote::{ToTokens, quote, quote_spanned};
use syn::parse::{ParseStream, Parser};
use syn::spanned::Spanned;
use syn::{Error, Result, Token, bracketed, parenthesized, token};

fn some(value: TokenStream) -> TokenStream {
    quote! { ::std::option::Option::Some(#value) }
}
fn none() -> TokenStream {
    quote! { ::std::option::Option::None }
}
/// The items in brackets, or a single one.
pub fn one_or_many<T>(input: ParseStream, parse: fn(ParseStream) -> Result<T>) -> Result<Vec<T>> {
    if !input.peek(token::Bracket) {
        return Ok(vec![parse(input)?]);
    }
    let content;
    bracketed!(content in input);
    Ok(content.parse_terminated(parse, Token![,])?.into_iter().collect())
}
/// A list with or without brackets: `sort [title: :asc]` or `sort title: :asc`.
fn items(input: ParseStream) -> Result<Vec<Item>> {
    if input.peek(token::Bracket) {
        let content;
        bracketed!(content in input);
        return term::parse_items(&content);
    }
    if !peek_key(input) {
        return Ok(vec![Item::Term(input.parse()?)]);
    }
    let mut items = vec![input.parse()?];
    while input.peek(Token![,]) {
        let ahead = input.fork();
        ahead.parse::<Token![,]>()?;
        if !peek_key(&ahead) {
            break;
        }
        input.parse::<Token![,]>()?;
        items.push(input.parse()?);
    }
    Ok(items)
}

// Scalars

pub fn boolean(input: ParseStream) -> Result<TokenStream> {
    match input.parse::<Term>()? {
        Term::Bool(value, _) => Ok(quote! { #value }),
        Term::Rust(rust) => Ok(expr::strip_parens(rust).to_token_stream()),
        other => Err(other.error("expected `true` or `false`")),
    }
}
pub fn string(input: ParseStream) -> Result<TokenStream> {
    match input.parse::<Term>()? {
        Term::Str(text) => Ok(quote! { ::std::string::String::from(#text) }),
        // `description: "text"` in a block reads as a quoted atom
        Term::Atom(name) if name.quoted => {
            let text = &name.text;
            Ok(quote! { ::std::string::String::from(#text) })
        }
        Term::Rust(rust) => Ok(
            quote_spanned! {at(rust.span())=> ::ash::__private::to::<::std::string::String>(#rust) },
        ),
        other => Err(other.error("expected a string")),
    }
}
/// `usize`, `u64` and so on: any number.
pub fn integer(input: ParseStream) -> Result<TokenStream> {
    match input.parse::<Term>()? {
        Term::Number(number, _) => Ok(number.to_token_stream()),
        Term::Rust(rust) => Ok(expr::strip_parens(rust).to_token_stream()),
        other => Err(other.error("expected a number")),
    }
}
/// `Option<u64>` from milliseconds or `:infinity`.
pub fn timeout(input: ParseStream) -> Result<TokenStream> {
    if input.peek(Token![:]) {
        let term: Term = input.parse()?;
        return match term.is_atom("infinity") {
            true => Ok(none()),
            false => Err(term.error("expected milliseconds or `:infinity`")),
        };
    }
    integer(input).map(some)
}
pub fn name(input: ParseStream) -> Result<TokenStream> {
    input.parse::<Term>()?.name()
}
/// `Option<Atom>`, where `nil` is allowed.
pub fn optional_name(input: ParseStream) -> Result<TokenStream> {
    match input.parse::<Term>()? {
        Term::Nil(_) => Ok(none()),
        term => term.name().map(some),
    }
}
pub fn names(input: ParseStream) -> Result<TokenStream> {
    input.parse::<Term>()?.names()
}
/// `Accept`
pub fn accept(input: ParseStream) -> Result<TokenStream> {
    accept_term(&input.parse()?)
}
pub fn accept_term(term: &Term) -> Result<TokenStream> {
    if let Term::All(_) = term {
        return Ok(quote! { ::ash::resource::Accept::All });
    }
    let is_all = |item: &Item| matches!(item, Item::Term(Term::All(_)));
    // `[:*, :private_name]`
    if let Term::List(items, _) = term
        && items.iter().any(is_all)
    {
        let names = items.iter().map(|item| match item {
            Item::Term(Term::All(_)) => Ok(quote! { ::std::vec![::ash::Atom::new("*")] }),
            Item::Term(term) => term.names(),
            Item::Pair(name, _) => Err(Error::new(name.span, "expected a name such as `:name`")),
        });
        let names = names.collect::<Result<Vec<_>>>()?;
        return Ok(quote! { ::ash::resource::Accept::Names([#(#names),*].concat()) });
    }
    let names = term.names()?;
    Ok(quote! { ::ash::resource::Accept::Names(#names) })
}

/// Defines conversions of names to the variants of an enum.
macro_rules! variants {
    ($($function:ident: $path:path { $($name:literal => $variant:ident),+ $(,)? })*) => {$(
        pub fn $function(input: ParseStream) -> Result<TokenStream> {
            let variant = variant(input, &[$(($name, stringify!($variant))),+])?;
            Ok(quote! { $path::#variant })
        }
    )*};
}
fn variant(input: ParseStream, variants: &[(&str, &str)]) -> Result<TokenStream> {
    let term: Term = input.parse()?;
    let names: Vec<&str> = variants.iter().map(|(name, _)| *name).collect();
    let name = match &term {
        Term::Atom(name) => name.clone(),
        Term::Bool(value, span) => Name::new(value.to_string(), *span),
        _ => return Err(term.error(format!("expected one of: {}", list(&names)))),
    };
    match variants.iter().find(|(known, _)| *known == name.text) {
        Some((_, variant)) => Ok(util::ident(variant, name.span).to_token_stream()),
        None => Err(util::unknown("value", &name, &names)),
    }
}
fn list(names: &[&str]) -> String {
    let names: Vec<String> = names
        .iter()
        .map(|n| if matches!(*n, "true" | "false") { format!("`{n}`") } else { format!("`:{n}`") })
        .collect();
    names.join(", ")
}
variants! {
    filterable: ::ash::resource::Filterable {
        "true" => Yes, "false" => No, "simple_equality" => SimpleEquality,
    }
    authorize_with: ::ash::resource::AuthorizeWith { "filter" => Filter, "error" => Error }
    multitenancy_mode: ::ash::resource::MultitenancyMode {
        "enforce" => Enforce, "allow_global" => AllowGlobal, "bypass" => Bypass,
        "bypass_all" => BypassAll,
    }
    multitenancy_strategy: ::ash::resource::MultitenancyStrategy {
        "context" => Context, "attribute" => Attribute,
    }
    countable: ::ash::resource::Countable {
        "true" => Yes, "false" => No, "by_default" => ByDefault,
    }
    bulk_strategy: ::ash::resource::BulkStrategy {
        "atomic" => Atomic, "atomic_batches" => AtomicBatches, "stream" => Stream,
    }
    signal_phase: ::ash::resource::SignalPhase {
        "before_action" => BeforeAction, "after_action" => AfterAction,
        "after_transaction" => AfterTransaction,
    }
    action_type: ::ash::resource::ActionType {
        "create" => Create, "read" => Read, "update" => Update, "destroy" => Destroy,
        "action" => Action,
    }
    access_type: ::ash::policy::AccessType {
        "strict" => Strict, "filter" => Filter, "runtime" => Runtime,
    }
    private_fields: ::ash::policy::PrivateFields {
        "show" => Show, "hide" => Hide, "include" => Include,
    }
    broadcast_type: ::ash::notifier::pub_sub::BroadcastType {
        "notification" => Notification, "phoenix_broadcast" => PhoenixBroadcast,
        "broadcast" => Broadcast,
    }
    bulk_transaction: ::ash::opts::BulkTransaction {
        "all" => All, "batch" => Batch, "false" => None,
    }
    stream_strategy: ::ash::opts::StreamStrategy {
        "keyset" => Keyset, "offset" => Offset, "full_read" => FullRead,
    }
    success_state: ::ash::reactor::SuccessState {
        "success" => Success, "partial_success" => PartialSuccess,
    }
    undo: ::ash::reactor::Undo {
        "always" => Always, "never" => Never, "outside_transaction" => OutsideTransaction,
    }
    log_level: ::ash::config::LogLevel {
        "debug" => Debug, "info" => Info, "warning" => Warn, "error" => Error,
    }
    authorize_when: ::ash::domain::AuthorizeWhen {
        "always" => Always, "by_default" => ByDefault, "when_requested" => WhenRequested,
    }
}
/// `Option<BulkStrategy>`, where `nil` is allowed.
pub fn optional_bulk_strategy(input: ParseStream) -> Result<TokenStream> {
    if util::peek_word(input, "nil") {
        input.parse::<Term>()?;
        return Ok(none());
    }
    bulk_strategy(input).map(some)
}
/// `Option<bool>`: `:data_layer_default` lets the data layer decide.
pub fn via_data_layer(input: ParseStream) -> Result<TokenStream> {
    let term: Term = input.parse()?;
    match &term {
        Term::Bool(value, _) => Ok(some(quote! { #value })),
        term if term.is_atom("data_layer_default") => Ok(none()),
        term => Err(term.error("expected `true`, `false` or `:data_layer_default`")),
    }
}
/// `Vec<BulkStrategy>`
pub fn bulk_strategies(input: ParseStream) -> Result<TokenStream> {
    let strategies = one_or_many(input, bulk_strategy)?;
    Ok(quote! { ::std::vec![#(#strategies),*] })
}
/// `LockType`
pub fn lock(input: ParseStream) -> Result<TokenStream> {
    match input.parse::<Term>()? {
        Term::Atom(name) => {
            let text = name.text;
            Ok(quote_spanned! {at(name.span)=> ::ash::data_layer::LockType::from(#text) })
        }
        Term::Str(text) => Ok(quote! { ::ash::data_layer::LockType::from(#text) }),
        other => {
            let value = other.value_in(Scope::Definition);
            Ok(quote! { ::ash::data_layer::LockType::from(#value) })
        }
    }
}
/// `Vec<ActionType>`
pub fn on(input: ParseStream) -> Result<TokenStream> {
    let types = one_or_many(input, action_type)?;
    Ok(quote! { ::std::vec![#(#types),*] })
}
pub fn upsert_fields(input: ParseStream) -> Result<TokenStream> {
    let path = quote! { ::ash::resource::UpsertFields };
    let term: Term = input.parse()?;
    match &term {
        term if term.is_atom("replace_all") => Ok(quote! { #path::ReplaceAll }),
        Term::Tuple(items, _) => match &items[..] {
            [kind, fields] if kind.is_atom("replace") => {
                let fields = fields.names()?;
                Ok(quote! { #path::Replace(#fields) })
            }
            [kind, fields] if kind.is_atom("replace_all_except") => {
                let fields = fields.names()?;
                Ok(quote! { #path::ReplaceAllExcept(#fields) })
            }
            _ => Err(term.error(
                "expected `:replace_all`, `{:replace, [..]}`, `{:replace_all_except, [..]}` or a \
                 list of fields",
            )),
        },
        term => {
            let fields = term.names()?;
            Ok(quote! { #path::Fields(#fields) })
        }
    }
}
/// `(Option<Atom>, Option<Atom>)`
pub fn temporal_keys(input: ParseStream) -> Result<TokenStream> {
    let term: Term = input.parse()?;
    let Term::Tuple(items, _) = &term else {
        return Err(term.error("expected `{:source_period, :destination_period}`"));
    };
    let [source, destination] = &items[..] else {
        return Err(term.error("expected `{:source_period, :destination_period}`"));
    };
    let name = |term: &Term| match term {
        Term::Nil(_) => Ok(none()),
        term => term.name().map(some),
    };
    let (source, destination) = (name(source)?, name(destination)?);
    Ok(quote! { (#source, #destination) })
}
/// `Vec<(Atom, Atom)>` from `[:a, b: :c]`.
pub fn mapping(input: ParseStream) -> Result<TokenStream> {
    let pairs = items(input)?
        .iter()
        .map(|item| match item {
            Item::Pair(name, field) => {
                let (name, field) = (name.atom(), field.name()?);
                Ok(quote! { (#name, #field) })
            }
            Item::Term(Term::Tuple(items, _)) if items.len() == 2 => {
                let (name, field) = (items[0].name()?, items[1].name()?);
                Ok(quote! { (#name, #field) })
            }
            Item::Term(term) => {
                let name = term.name()?;
                Ok(quote! { (#name, #name) })
            }
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(quote! { ::std::vec![#(#pairs),*] })
}
/// `Vec<(Atom, Expr)>` from `[a: value]`, where values may be templates.
pub fn assignments(input: ParseStream) -> Result<TokenStream> {
    let pairs = items(input)?
        .iter()
        .map(|item| match item {
            Item::Pair(name, term) => {
                let (name, value) = (name.atom(), term.expr_in(Scope::Definition));
                Ok(quote! { (#name, #value) })
            }
            Item::Term(term) => Err(term.error("expected `name: value`")),
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(quote! { ::std::vec![#(#pairs),*] })
}

/// `Labels` from `[ko: "가격", en: "Price", zh_TW: "價格"]`.
pub fn labels(input: ParseStream) -> Result<TokenStream> {
    let items = items(input)?;
    if let [Item::Term(Term::Rust(rust))] = items.as_slice() {
        return Ok(expr::strip_parens(rust.clone()).to_token_stream());
    }
    labels_of(&items)
}
pub fn labels_of(items: &[Item]) -> Result<TokenStream> {
    let usage =
        "expected names by language, as in `[ko: \"가격\", en: \"Price\", zh_TW: \"價格\"]`";
    let mut seen = std::collections::HashSet::new();
    let mut pairs = vec![];
    for item in items {
        let (language, text) = match item {
            Item::Pair(language, Term::Str(text)) => (language, text),
            Item::Pair(_, term) | Item::Term(term) => return Err(term.error(usage)),
        };
        let name = language.text.replace('_', "-");
        let code = name.split('-').next().unwrap_or_default();
        if !(2..=3).contains(&code.len()) || !code.chars().all(|char| char.is_ascii_lowercase()) {
            let message =
                format!("`{name}` is not a language, such as `ko`, `ja`, `en`, `zh_TW` or `zh_CN`");
            return Err(Error::new(language.span, message));
        }
        if text.value().trim().is_empty() {
            return Err(Error::new(text.span(), "the name is empty"));
        }
        if !seen.insert(name.clone()) {
            return Err(Error::new(language.span, format!("there are two names for `{name}`")));
        }
        pairs.push(quote! { (#name, #text) });
    }
    Ok(quote! { ::ash::Labels::new([#(#pairs),*]) })
}

// Structured values

/// `Keyword`, for constraints.
pub fn constraints(input: ParseStream) -> Result<TokenStream> {
    let span = input.span();
    if input.peek(token::Bracket) || !peek_key(input) {
        return input.parse::<Term>()?.keyword(Scope::Definition);
    }
    Term::List(items(input)?, span).keyword(Scope::Definition)
}
pub fn map(input: ParseStream) -> Result<TokenStream> {
    input.parse::<Term>()?.map(Scope::Definition)
}
/// `DefaultValue`: a value, or a function that is called for each record.
pub fn default_value(input: ParseStream) -> Result<TokenStream> {
    let term: Term = input.parse()?;
    let path = quote! { ::ash::resource::DefaultValue };
    if let Term::Rust(rust) = &term
        && let Some((arity, label)) = term::function(rust)
    {
        if arity.is_some_and(|arity| arity > 0) {
            return Err(term.error("expected a function without arguments"));
        }
        return Ok(quote_spanned! {at(rust.span())=> #path::lazy(#label, #rust) });
    }
    let value = term.value_in(Scope::Definition);
    Ok(quote_spanned! {at(term.span())=> #path::Value(#value) })
}
/// `TypeRef`
pub fn type_ref(input: ParseStream) -> Result<TokenStream> {
    let error = "expected a type: `:string`, `{:array, :string}`, or the path of a type";
    if input.peek(Token![:]) && !input.peek(Token![::]) {
        return match input.parse::<Term>()? {
            Term::Atom(name) => {
                let text = &name.text;
                Ok(quote_spanned! {at(name.span)=> ::ash::TypeRef::from(#text) })
            }
            other => Err(other.error(error)),
        };
    }
    if input.peek(token::Brace) {
        let content;
        syn::braced!(content in input);
        let array: Term = content.parse()?;
        if !array.is_atom("array") {
            return Err(array.error(error));
        }
        content.parse::<Token![,]>()?;
        let inner = type_ref(&content)?;
        content.parse::<Option<Token![,]>>()?;
        return Ok(quote! { ::ash::TypeRef::array(#inner) });
    }
    if let Ok(path) = input.fork().call(path_before_option) {
        path_before_option(input)?;
        return Ok(quote_spanned! {at(path.span())=> <#path as ::ash::types::AsType>::type_ref() });
    }
    let rust = term::parse_rust(input).map_err(|e| Error::new(e.span(), error))?;
    Ok(quote_spanned! {at(rust.span())=> ::ash::__private::to::<::ash::TypeRef>(#rust) })
}
/// A path that is not called.
fn path_before_option(input: ParseStream) -> Result<syn::Path> {
    let path: syn::Path = input.parse()?;
    if input.peek(token::Paren) || input.peek(Token![!]) || input.peek(Token![.]) {
        return Err(input.error("not a path"));
    }
    Ok(path)
}
/// `Expr`
pub fn expression(input: ParseStream) -> Result<TokenStream> {
    Ok(input.parse::<Term>()?.expr_in(Scope::Definition))
}
/// `Expr` for filters: an expression, or a keyword list such as `[hidden: false]`.
pub fn filter_value(input: ParseStream) -> Result<TokenStream> {
    if input.peek(token::Bracket) || peek_key(input) {
        let span = input.span();
        return Ok(filter_items(&items(input)?, &[])
            .unwrap_or_else(|| quote_spanned! {at(span)=> ::ash::Expr::from(true) }));
    }
    expression(input)
}
/// The names of operators in filter statements, with their symbols.
const FILTER_OPERATORS: &[(&str, &str)] = &[
    ("eq", "=="),
    ("equals", "=="),
    ("not_eq", "!="),
    ("not_equals", "!="),
    ("in", "in"),
    ("is_nil", "is_nil"),
    ("less_than", "<"),
    ("lt", "<"),
    ("less_than_or_equal", "<="),
    ("lte", "<="),
    ("greater_than", ">"),
    ("gt", ">"),
    ("greater_than_or_equal", ">="),
    ("gte", ">="),
];
/// The functions that can be used like operators in filter statements.
const FILTER_FUNCTIONS: &[&str] = &[
    "contains",
    "has",
    "intersects",
    "is_distinct_from",
    "is_not_distinct_from",
    "range_adjacent",
    "range_contains",
    "range_overlaps",
    "string_ends_with",
    "string_starts_with",
];
fn filter_operator(name: &str) -> Option<&'static str> {
    FILTER_OPERATORS.iter().find(|(known, _)| *known == name).map(|(_, symbol)| *symbol)
}
/// Whether a list is about the value of a field, like `[greater_than: 1]`, and not about the fields
/// of a related record.
fn is_about_value(items: &[Item]) -> bool {
    term::is_keyword(items)
        && term::pairs(items).all(|(name, term)| match (name.text.as_str(), term) {
            ("not", Term::List(items, _)) if term::is_keyword(items) => is_about_value(items),
            ("not", _) => true,
            // The value is the name of a field
            ("is_nil", Term::Atom(_)) => false,
            (name, _) => filter_operator(name).is_some() || FILTER_FUNCTIONS.contains(&name),
        })
}
fn join_filters(
    function: TokenStream,
    filters: impl IntoIterator<Item = TokenStream>,
) -> Option<TokenStream> {
    filters.into_iter().reduce(|left, right| quote! { #function(#left, #right) })
}
/// Turns `[title: "x", score: [greater_than: 1], author: [name: "y"], or: [[a: 1], [b: 2]]]` into
/// an expression.
fn filter_items(items: &[Item], path: &[&str]) -> Option<TokenStream> {
    let filters = items.iter().filter_map(|item| match item {
        Item::Pair(name, term) => filter_pair(name, term, path),
        Item::Term(Term::List(items, _)) => filter_items(items, path),
        Item::Term(term) => Some(term.expr_in(Scope::Definition)),
    });
    join_filters(quote! { ::ash::__private::and }, filters)
}
fn filter_pair(name: &Name, term: &Term, path: &[&str]) -> Option<TokenStream> {
    let text = name.text.as_str();
    let field = |text: &str| match path {
        [] => quote_spanned! {at(name.span)=> ::ash::Expr::field(#text) },
        path => quote_spanned! {at(name.span)=> ::ash::Expr::related_field(&[#(#path),*], #text) },
    };
    match (text, term) {
        ("and" | "or" | "not", Term::List(items, _)) => combine_filters(text, items, path),
        ("not", term) => {
            let filter = term.expr_in(Scope::Definition);
            Some(quote! { ::ash::__private::not(#filter) })
        }
        ("is_nil", Term::Atom(name)) => {
            let field = field(&name.text);
            Some(quote! { ::ash::Expr::call("is_nil", ::std::vec![#field]) })
        }
        (_, Term::List(items, _)) if is_about_value(items) => value_filter(&field(text), items),
        (_, Term::List(items, _)) if term::is_keyword(items) => {
            let path: Vec<&str> = path.iter().copied().chain([text]).collect();
            filter_items(items, &path)
        }
        (_, term) => {
            let (field, value) = (field(text), term.expr_in(Scope::Definition));
            Some(quote! { ::ash::Expr::op("==", #field, #value) })
        }
    }
}
/// The predicates in a list such as `[greater_than: 1, not: [in: [3, 4]]]`.
fn value_filter(field: &TokenStream, items: &[Item]) -> Option<TokenStream> {
    let filters = term::pairs(items).filter_map(|(name, term)| match (name.text.as_str(), term) {
        ("not", Term::List(items, _)) if term::is_keyword(items) => {
            let filter = value_filter(field, items)?;
            Some(quote! { ::ash::__private::not(#filter) })
        }
        ("not", value) => {
            let value = value.expr_in(Scope::Definition);
            Some(quote! { ::ash::__private::not(::ash::Expr::op("==", #field, #value)) })
        }
        (name, value) => {
            let value = value.expr_in(Scope::Definition);
            Some(match filter_operator(name) {
                Some(symbol) => quote! { ::ash::Expr::op(#symbol, #field, #value) },
                None => quote! { ::ash::Expr::call(#name, ::std::vec![#field, #value]) },
            })
        }
    });
    join_filters(quote! { ::ash::__private::and }, filters)
}
/// `and: [[..], [..]]`, `or: [..]` and `not: [..]`. The entries of a keyword list are alternatives
/// for `or`.
fn combine_filters(operator: &str, items: &[Item], path: &[&str]) -> Option<TokenStream> {
    let filters = items.chunks(1).filter_map(|item| filter_items(item, path));
    match operator {
        "or" => join_filters(quote! { ::ash::__private::or }, filters),
        "and" => join_filters(quote! { ::ash::__private::and }, filters),
        _ => {
            let filter = join_filters(quote! { ::ash::__private::and }, filters)?;
            Some(quote! { ::ash::__private::not(#filter) })
        }
    }
}

fn sort_order(term: &Term) -> Result<TokenStream> {
    let orders = [
        ("asc", "Asc"),
        ("desc", "Desc"),
        ("asc_nils_first", "AscNilsFirst"),
        ("asc_nils_last", "AscNilsLast"),
        ("desc_nils_first", "DescNilsFirst"),
        ("desc_nils_last", "DescNilsLast"),
    ];
    let names: Vec<&str> = orders.iter().map(|(name, _)| *name).collect();
    match term {
        Term::Atom(name) => match orders.iter().find(|(order, _)| *order == name.text) {
            Some((_, variant)) => {
                let variant = util::ident(variant, name.span);
                Ok(quote! { ::ash::sort::SortOrder::#variant })
            }
            None => Err(util::unknown("sort order", name, &names)),
        },
        Term::Rust(rust) => Ok(rust.to_token_stream()),
        other => Err(other.error(format!("expected one of: {}", list(&names)))),
    }
}
/// `SortInput`
pub fn sort(input: ParseStream) -> Result<TokenStream> {
    let mut sorts = vec![];
    if input.peek(token::Bracket) {
        let content;
        bracketed!(content in input);
        while !content.is_empty() {
            sorts.push(parse_sort_item(&content)?);
            if !content.is_empty() {
                content.parse::<Token![,]>()?;
            }
        }
    } else if peek_key(input) {
        for item in items(input)? {
            sorts.push(sort_item(&item)?);
        }
    } else {
        sorts.push(parse_sort_item(input)?);
    }
    Ok(quote! { ::ash::sort::SortInput(::std::vec![#(#sorts),*]) })
}
/// `:name`, `name: :desc`, `calc(..)`, `{calc(..), :desc}` and so on, as a `SortInputItem`.
fn parse_sort_item(input: ParseStream) -> Result<TokenStream> {
    let (field, order) = if peek_calc(input) {
        (calculation_sort(input)?, quote! { ::ash::sort::SortOrder::Asc })
    } else if input.peek(token::Brace) && first_in_group(input, peek_calc) {
        let content;
        syn::braced!(content in input);
        let field = calculation_sort(&content)?;
        content.parse::<Token![,]>()?;
        (field, sort_order(&content.parse()?)?)
    } else {
        return sort_item(&input.parse()?);
    };
    Ok(quote! { ::ash::sort::SortInputItem { field: #field, order: #order } })
}
/// Tests the contents of the group that comes next.
fn first_in_group(input: ParseStream, test: fn(ParseStream) -> bool) -> bool {
    let Ok(group) = input.fork().parse::<proc_macro2::Group>() else { return false };
    let test = |content: ParseStream| {
        let result = test(content);
        content.parse::<TokenStream>()?;
        Ok(result)
    };
    test.parse2(group.stream()).unwrap_or(false)
}
fn peek_calc(input: ParseStream) -> bool {
    util::peek_call(input, "calc") || util::peek_call(input, "expr_sort")
}
/// `calc(expression, type: :integer)` or `expr_sort(expression, :integer)`, as a `SortField`.
fn calculation_sort(input: ParseStream) -> Result<TokenStream> {
    input.parse::<syn::Ident>()?;
    let content;
    parenthesized!(content in input);
    // The expression ends at the first comma outside of groups
    let mut tokens = TokenStream::new();
    while !content.is_empty() && !content.peek(Token![,]) {
        content.parse::<proc_macro2::TokenTree>()?.to_tokens(&mut tokens);
    }
    let expression: expr::Node = syn::parse2(tokens)?;
    if content.is_empty() {
        return Ok(quote! { ::ash::sort::SortField::Expr(#expression) });
    }
    content.parse::<Token![,]>()?;
    let (mut type_, mut constraints_) = (none(), quote! { ::ash::Keyword::new() });
    let mut name = quote! { "__calc__" };
    while !content.is_empty() {
        if peek_key(&content) {
            let key: Name = content.parse()?;
            content.parse::<Token![:]>()?;
            match key.text.as_str() {
                "type" => type_ = some(type_ref(&content)?),
                "constraints" => constraints_ = constraints(&content)?,
                "name" => name = content.parse::<Term>()?.name()?,
                _ => return Err(util::unknown("option", &key, &["type", "constraints", "name"])),
            }
        } else {
            type_ = some(type_ref(&content)?);
        }
        content.parse::<Option<Token![,]>>()?;
    }
    Ok(quote! {
        ::ash::sort::SortField::Calculation(::std::sync::Arc::new(
            ::ash::resource::unwrap_definition(
                "calc",
                ::ash::query::QueryCalculation::from_expr(#name, #expression, #type_, #constraints_),
            )
        ))
    })
}
fn sort_item(item: &Item) -> Result<TokenStream> {
    let path = quote! { ::ash::sort::SortInputItem };
    Ok(match item {
        Item::Pair(name, Term::Tuple(items, _)) => {
            let [args, order] = &items[..] else {
                return Err(Error::new(name.span, "expected `name: {%{argument: value}, :asc}`"));
            };
            let (text, args) = (&name.text, args.map(Scope::Definition)?);
            let order = sort_order(order)?;
            quote! { #path::from((#text, #args, #order)) }
        }
        Item::Pair(name, order) => {
            let (text, order) = (&name.text, sort_order(order)?);
            quote! { #path::from((#text, #order)) }
        }
        Item::Term(Term::Atom(name)) => {
            let text = &name.text;
            quote! { #path::from(#text) }
        }
        Item::Term(Term::Str(text)) => quote! { #path::from(#text) },
        Item::Term(Term::Tuple(items, _)) if items.len() == 2 => {
            let (field, order) = (&items[0], sort_order(&items[1])?);
            let field = match field {
                Term::Atom(name) => name.atom(),
                Term::Str(text) => text.to_token_stream(),
                Term::Expr(expr, _) => expr.clone(),
                Term::Rust(rust) => rust.to_token_stream(),
                other => return Err(other.error("expected a field, a string or an expression")),
            };
            quote! { #path::from((#field, #order)) }
        }
        Item::Term(Term::Expr(expr, _)) => {
            quote! { #path::from((#expr, ::ash::sort::SortOrder::Asc)) }
        }
        Item::Term(Term::Rust(rust)) => {
            let rust = expr::strip_parens(rust.clone());
            quote! { ::ash::__private::to::<#path>(#rust) }
        }
        Item::Term(other) => {
            return Err(other.error("expected a field, as in `[:title, inserted_at: :desc]`"));
        }
    })
}

/// `LoadStatement`
pub fn load(input: ParseStream) -> Result<TokenStream> {
    load_items(&items(input)?)
}
fn load_items(items: &[Item]) -> Result<TokenStream> {
    let items = items.iter().map(load_item).collect::<Result<Vec<_>>>()?;
    Ok(quote! { ::ash::LoadStatement(::std::vec![#(#items),*]) })
}
fn load_item(item: &Item) -> Result<TokenStream> {
    let path = quote! { ::ash::load::LoadItem };
    let nested = |term: &Term| match term {
        Term::List(items, _) => load_items(items),
        term => {
            let name = term.name()?;
            Ok(quote! { ::ash::LoadStatement::from(#name) })
        }
    };
    Ok(match item {
        Item::Pair(name, value) => {
            let name = name.atom();
            let value = match value {
                Term::Map(..) => value.map(Scope::Definition)?,
                Term::Tuple(items, _) if items.len() == 2 => {
                    let (args, nested) = (items[0].map(Scope::Definition)?, nested(&items[1])?);
                    quote! { (#args, #nested) }
                }
                Term::Rust(rust) if !matches!(rust, syn::Expr::Path(_)) => {
                    expr::strip_parens(rust.clone()).to_token_stream()
                }
                value => nested(value)?,
            };
            quote! { #path::from((#name, #value)) }
        }
        Item::Term(Term::All(_)) => quote! { #path::All },
        Item::Term(Term::Rust(rust)) => {
            let rust = expr::strip_parens(rust.clone());
            quote! { ::ash::__private::to::<#path>(#rust) }
        }
        Item::Term(term) => {
            let name = term.name()?;
            quote! { #path::from(#name) }
        }
    })
}

// References

pub fn domain(input: ParseStream) -> Result<TokenStream> {
    Ok(domain_ref(&input.parse::<syn::Path>()?))
}
pub fn resource(input: ParseStream) -> Result<TokenStream> {
    Ok(resource_ref(&input.parse::<syn::Path>()?))
}
pub fn resources(input: ParseStream) -> Result<TokenStream> {
    let resources = one_or_many(input, resource)?;
    Ok(quote! { ::std::vec![#(#resources),*] })
}
pub fn signals_ref(path: &syn::Path) -> TokenStream {
    quote_spanned! {at(path.span())=> <#path>::signals() }
}
/// A `&'static dyn Trait` from the path of a unit struct, or from any constant expression.
pub fn module(rust: &syn::Expr) -> TokenStream {
    let rust = expr::strip_parens(rust.clone());
    quote_spanned! {at(rust.span())=> &#rust }
}
/// `Vec<&'static dyn Trait>`
pub fn modules(input: ParseStream) -> Result<TokenStream> {
    let modules = one_or_many(input, term::parse_rust)?;
    let modules = modules.iter().map(module);
    Ok(quote! { ::std::vec![#(#modules),*] })
}
/// `Vec<Arc<dyn Validation>>`
pub fn validations(input: ParseStream) -> Result<TokenStream> {
    Kind::Validation.parse_list(input)
}

/// Something that is implemented by a function or by a type: the function is wrapped by `helper`,
/// and a value of the type by `Arc::new`.
pub fn implementation(input: ParseStream, helper: TokenStream) -> Result<TokenStream> {
    let rust = term::parse_implementation(input)?;
    Ok(match term::function(&rust) {
        Some(_) => quote_spanned! {at(rust.span())=> #helper(#rust) },
        None => {
            let rust = expr::strip_parens(rust);
            quote_spanned! {at(rust.span())=> ::std::sync::Arc::new(#rust) }
        }
    })
}
/// `Arc<dyn Fn(..)>`
pub fn function(input: ParseStream) -> Result<TokenStream> {
    let rust = parse_function(input)?;
    Ok(quote_spanned! {at(rust.span())=> ::std::sync::Arc::new(#rust) })
}
/// `ErrorHandler`
pub fn error_handler(input: ParseStream) -> Result<TokenStream> {
    let rust = parse_function(input)?;
    Ok(quote_spanned! {at(rust.span())=> ::ash::__private::error_handler(#rust) })
}
fn parse_function(input: ParseStream) -> Result<syn::Expr> {
    let rust = term::parse_rust(input)?;
    match &rust {
        syn::Expr::Path(path) if path_is_camel(&path.path) => {
            Err(Error::new(path.span(), "expected a function or a closure"))
        }
        _ => Ok(rust),
    }
}
