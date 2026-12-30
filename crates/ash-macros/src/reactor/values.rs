//! What the options of steps have as values: templates, functions and names.

use super::scope;
use crate::entity::{Entity, Head, Opt, Spec, taken, with};
use crate::expr;
use crate::term::{self, Item, Scope, Term};
use crate::util::at;
use crate::util::{self, Name, peek_call};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Result, Token, bracketed, parenthesized, token};

/// Everything that can follow a step or an option after a comma.
pub const SIBLINGS: &[&str] = &[
    "action",
    "actor",
    "allow_async?",
    "argument",
    "around",
    "ash",
    "ash_step",
    "async?",
    "authorize?",
    "backoff",
    "bulk_create",
    "bulk_destroy",
    "bulk_update",
    "by",
    "change",
    "collect",
    "compensate",
    "compose",
    "context",
    "create",
    "debug",
    "default",
    "description",
    "destroy",
    "domain",
    "fail_if_invalid?",
    "fail_on_not_found?",
    "flunk",
    "get",
    "group",
    "guard",
    "initial",
    "input",
    "inputs",
    "level",
    "load",
    "map",
    "matches?",
    "max_retries",
    "middlewares",
    "notification_metadata",
    "on",
    "only_when_valid?",
    "read",
    "read_one",
    "recurse",
    "return",
    "return_destroyed?",
    "run",
    "source",
    "step",
    "switch",
    "template",
    "tenant",
    "transaction",
    "transform",
    "undo",
    "undo_action",
    "update",
    "upsert?",
    "upsert_identity",
    "wait_for",
    "where",
];

/// `:name`
pub fn name_of(input: ParseStream) -> Result<Name> {
    match input.parse::<Term>()? {
        Term::Atom(name) => Ok(name),
        other => Err(other.error("expected a name such as `:name`")),
    }
}
/// `:name` or a list of names.
pub fn names_of(input: ParseStream) -> Result<Vec<Name>> {
    crate::convert::one_or_many(input, name_of)
}
/// `return :step`
pub const fn returns() -> Opt {
    with("return", returned, |name| quote! { __e = __e.returns(#name); })
}
fn returned(input: ParseStream) -> Result<TokenStream> {
    let name = name_of(input)?;
    scope::returns(&name);
    let text = &name.text;
    Ok(quote! { #text })
}

const TEMPLATES: &[&str] = &["input", "result", "element", "value"];
const EXPECTED: &str = "expected `input(:name)`, `result(:step)`, `element(:map)`, `value(..)`, or a \
                        Rust expression in parentheses";

pub fn peek_template(input: ParseStream) -> bool {
    TEMPLATES.iter().any(|name| peek_call(input, name))
}
/// Where a value comes from, as a `Template`: `result(:user, [:address, :city])`.
pub fn template(input: ParseStream) -> Result<TokenStream> {
    let Some(kind) = TEMPLATES.iter().find(|name| peek_call(input, name)) else {
        let ahead = input.fork();
        if input.peek(token::Paren) {
            let rust = expr::strip_parens(term::parse_rust(input)?);
            return Ok(quote_spanned! {at(rust.span())=> ::ash::reactor::Template::from(#rust) });
        }
        if let Ok(name) = ahead.parse::<Name>()
            && ahead.peek(token::Paren)
            && util::suggestion(&name.text, TEMPLATES).is_some()
        {
            return Err(util::unknown("template", &name, TEMPLATES));
        }
        return Err(input.error(EXPECTED));
    };
    let span = input.parse::<Name>()?.span;
    let content;
    parenthesized!(content in input);
    if *kind == "value" {
        let value = value(&content, span)?;
        return Ok(quote_spanned! {at(span)=> <::ash::reactor::Template>::from(#value) });
    }
    let name = name_of(&content)?;
    let function = match *kind {
        "input" => {
            scope::use_input(&name);
            quote! { input }
        }
        "result" => {
            scope::use_step(&name);
            quote! { result }
        }
        _ => {
            scope::use_element(&name)?;
            quote! { element }
        }
    };
    let keys = path(&content)?;
    let text = &name.text;
    Ok(quote_spanned! {at(span)=>
        ::ash::reactor::#function::<::ash::Value>(#text)#(.at(#keys))*
    })
}
/// `, [:address, 0]` or `, :address`
fn path(input: ParseStream) -> Result<Vec<TokenStream>> {
    if input.is_empty() {
        return Ok(vec![]);
    }
    input.parse::<Token![,]>()?;
    if input.is_empty() {
        return Ok(vec![]);
    }
    let keys = match input.parse::<Term>()? {
        Term::List(items, span) => items
            .into_iter()
            .map(|item| match item {
                Item::Term(term) => Ok(term),
                Item::Pair(..) => Err(Error::new(span, "expected a path such as `[:address, 0]`")),
            })
            .collect::<Result<Vec<_>>>()?,
        term => vec![term],
    };
    if !input.is_empty() {
        return Err(input.error("unexpected token, a path is written as `[:address, 0]`"));
    }
    keys.iter()
        .map(|key| match key {
            Term::Atom(name) => Ok(name.text.to_token_stream()),
            Term::Str(text) => Ok(text.to_token_stream()),
            Term::Number(number, _) => Ok(quote! { #number as usize }),
            other => Err(other.error("expected the name of a field or the position in a list")),
        })
        .collect()
}
/// The contents of `value(..)`: a value, or the pairs of a keyword list.
fn value(input: ParseStream, span: Span) -> Result<TokenStream> {
    let items = term::parse_items(input)?;
    if let [Item::Term(term)] = items.as_slice() {
        return Ok(term.value_in(Scope::Definition));
    }
    if !term::is_keyword(&items) {
        return Err(Error::new(span, "expected `value(..)` with a single value"));
    }
    Ok(Term::List(items, span).value_in(Scope::Definition))
}

static TRANSFORM: Spec =
    Spec { label: "value", options: &[&[taken("transform", function::<1>)]], nested: &[] };
/// A [`template`] that a function can change, as something that converts into a `Source`:
/// `result(:user) { transform |user| .. }`.
pub fn source(input: ParseStream) -> Result<TokenStream> {
    if input.peek(token::Paren) {
        let rust = expr::strip_parens(term::parse_rust(input)?);
        return transformed(
            quote_spanned! {at(rust.span())=> ::ash::reactor::Source::from(#rust) },
            input,
        );
    }
    let template = template(input)?;
    transformed(template, input)
}
/// Applies the `transform` that may follow.
pub fn transformed(source: TokenStream, input: ParseStream) -> Result<TokenStream> {
    let head = Head { name: Name::new("transform", input.span()), docs: None };
    let entity = Entity::parse(&head, input, &TRANSFORM, SIBLINGS)?;
    Ok(match entity.take("transform") {
        Some(f) => quote_spanned! {at(f.span())=> ::ash::__private::reactor::map(#source, #f) },
        None => quote! { ::ash::reactor::Source::from(#source) },
    })
}
/// What to load: a [`source`], or the names themselves.
pub fn load_source(input: ParseStream) -> Result<TokenStream> {
    if peek_template(input) || input.peek(token::Paren) {
        return source(input);
    }
    let load = crate::convert::load(input)?;
    transformed(load, input)
}
/// A [`source`], or a map.
pub fn map_source(input: ParseStream) -> Result<TokenStream> {
    if !input.peek(Token![%]) && !input.peek(token::Bracket) {
        return source(input);
    }
    let map = crate::convert::map(input)?;
    transformed(quote! { ::ash::Value::from(#map) }, input)
}
/// A [`source`], or the path of a resource.
pub fn initial(input: ParseStream) -> Result<TokenStream> {
    if peek_template(input) || input.peek(token::Paren) {
        return source(input);
    }
    let path: syn::Path = input.parse().map_err(|error| Error::new(error.span(), EXPECTED))?;
    if input.peek(token::Paren) {
        return Err(Error::new(path.span(), EXPECTED));
    }
    let resource = resource(&path);
    Ok(quote! { ::ash::reactor::Source::from(::ash::Value::from(#resource)) })
}
/// A `Resource` expression.
pub fn resource(path: &syn::Path) -> TokenStream {
    quote_spanned! {at(path.span())=> <#path as ::ash::ResourceModule>::try_resource()? }
}

/// `%{title: input(:title)}`, `[title: input(:title)]` or `title: input(:title)`.
pub fn named_sources(input: ParseStream) -> Result<Vec<(Name, TokenStream)>> {
    if input.peek(Token![%]) {
        input.parse::<Token![%]>()?;
        let content;
        syn::braced!(content in input);
        return pairs(&content, true);
    }
    if input.peek(token::Bracket) {
        let content;
        bracketed!(content in input);
        return pairs(&content, true);
    }
    pairs(input, false)
}
fn pairs(input: ParseStream, enclosed: bool) -> Result<Vec<(Name, TokenStream)>> {
    let mut pairs: Vec<(Name, TokenStream)> = vec![];
    while !input.is_empty() {
        let name = if input.peek(syn::LitStr) {
            let text: syn::LitStr = input.parse()?;
            Name::new(text.value(), text.span())
        } else if input.peek(Token![:]) {
            name_of(input)?
        } else {
            input.parse().map_err(|error| {
                Error::new(error.span(), "expected `name: input(:name)` or a map of them")
            })?
        };
        if input.peek(Token![=>]) {
            input.parse::<Token![=>]>()?;
        } else {
            input.parse::<Token![:]>()?;
        }
        if pairs.iter().any(|(other, _)| other.text == name.text) {
            let message = format!("`{}` is given more than once", name.text);
            return Err(Error::new(name.span, message));
        }
        let template = template(input)?;
        pairs.push((name, template));
        // Without brackets, the list ends where no other pair follows
        let ahead = input.fork();
        let more = ahead.parse::<Token![,]>().is_ok() && (enclosed || util::peek_key(&ahead));
        if !more {
            if enclosed && !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
            break;
        }
        input.parse::<Token![,]>()?;
    }
    Ok(pairs)
}

/// The path of a function, or a closure. Closures can leave out the last of the `N` parameters.
pub fn function<const N: usize>(input: ParseStream) -> Result<TokenStream> {
    let rust = term::parse_rust(input)?;
    padded(rust, N)
}
pub fn padded(rust: syn::Expr, arity: usize) -> Result<TokenStream> {
    match rust {
        syn::Expr::Closure(mut closure) => {
            if closure.inputs.len() > arity {
                let message = match arity {
                    1 => "expected a function with a single argument".to_owned(),
                    _ => format!("expected a function with at most {arity} arguments"),
                };
                return Err(Error::new(closure.inputs[arity].span(), message));
            }
            while closure.inputs.len() < arity {
                closure.inputs.push(syn::parse_quote! { _ });
            }
            Ok(closure.to_token_stream())
        }
        syn::Expr::Path(path) if term::path_is_camel(&path.path) => {
            Err(Error::new(path.span(), "expected a function or a closure"))
        }
        rust => Ok(expr::strip_parens(rust).to_token_stream()),
    }
}
/// A closure or the path of a function, and not the implementation of a step.
pub fn is_function(rust: &syn::Expr) -> bool {
    term::function(rust).is_some()
}
