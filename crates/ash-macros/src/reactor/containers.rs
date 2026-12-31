//! Steps that contain other steps.

use super::steps::{COMMON, define};
use super::values::{SIBLINGS, function, padded, resource, returns, template};
use super::{and_steps, scope};
use crate::convert::*;
use crate::entity::{Entity, Head, Spec, comma, taken, with};
use crate::term;
use crate::util;
use crate::util::at;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Result, token};

/// The entities of steps that have arguments and contain other steps.
macro_rules! arguments_and_steps {
    () => {
        and_steps![
            ("argument", super::steps::argument),
            ("guard", super::steps::guard),
            ("where", super::steps::where_),
            super::steps::WAIT_FOR,
        ]
    };
}

static TRANSACTION: Spec = Spec {
    label: "transaction",
    options: &[
        COMMON,
        &[with("timeout", timeout, |value| quote! { __e = __e.timeout(#value); }), returns()],
    ],
    nested: and_steps![
        ("guard", super::steps::guard),
        ("where", super::steps::where_),
        super::steps::WAIT_FOR,
    ],
};
/// `transaction :name, [Post, Author] { create ..  return :post }`
pub fn transaction(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        comma(input, "transaction :name, [Resource] { .. }")?;
        let resources = one_or_many(input, |input| Ok(resource(&input.parse()?)))?;
        let entity = Entity::parse(head, input, &TRANSACTION, SIBLINGS)?;
        let text = &name.text;
        Ok(entity.build(quote! {
            ::ash::reactor::transaction(#text, ::std::vec![#(#resources),*])
        }))
    })
}

const ALLOW_ASYNC: crate::entity::Opt =
    with("allow_async?", boolean, |value| quote! { __e = __e.allow_async(#value); });

static MAP: Spec = Spec {
    label: "map",
    options: &[
        COMMON,
        &[
            taken("source", template),
            // The results are always in the order of the source
            taken("strict_ordering?", boolean),
            with("batch_size", integer, |n| quote! { __e = __e.batch_size(#n); }),
            ALLOW_ASYNC,
            returns(),
        ],
    ],
    nested: arguments_and_steps!(),
};
/// `map :name { source input(:items)  step .. }`
pub fn map(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Map, |name| {
        let entity = Entity::parse_bare(head, input, &MAP)?;
        let Some(source) = entity.take("source") else {
            return Err(Error::new(
                name.span,
                "`source` is required, as in `source input(:items)`",
            ));
        };
        let text = &name.text;
        Ok(entity.build(quote! { ::ash::reactor::ForEach::new(#text, #source) }))
    })
}

static GROUP: Spec = Spec {
    label: "group",
    options: &[
        COMMON,
        &[
            with("before_all", before_all, |f| {
                quote_spanned! {at(f.span())=> __e = ::ash::__private::reactor::#f; }
            }),
            with("after_all", function::<1>, |f| {
                quote_spanned! {at(f.span())=> __e = ::ash::__private::reactor::after_all(__e, #f); }
            }),
            ALLOW_ASYNC,
        ],
    ],
    nested: arguments_and_steps!(),
};
/// How many parameters a closure has.
fn arity(rust: &syn::Expr) -> Option<usize> {
    match rust {
        syn::Expr::Closure(closure) => Some(closure.inputs.len()),
        _ => None,
    }
}
/// The call that sets the function, which can also change the steps.
fn before_all(input: ParseStream) -> Result<TokenStream> {
    let rust = term::parse_rust(input)?;
    let changes_steps = arity(&rust) == Some(3);
    let f = padded(rust, if changes_steps { 3 } else { 2 })?;
    Ok(match changes_steps {
        true => quote_spanned! {at(f.span())=> before_all_steps(__e, #f) },
        false => quote_spanned! {at(f.span())=> before_all(__e, #f) },
    })
}
/// `group :name { before_all |arguments, context| ..  after_all |results| ..  step .. }`
pub fn group(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::GivesInputs, |name| {
        let entity = Entity::parse_bare(head, input, &GROUP)?;
        let text = &name.text;
        Ok(entity.build(quote! { ::ash::reactor::Group::new(#text) }))
    })
}

static AROUND: Spec =
    Spec { label: "around", options: &[COMMON, &[ALLOW_ASYNC]], nested: arguments_and_steps!() };
/// `around :name, |arguments, context, run| .. { step .. }`
pub fn around(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::GivesInputs, |name| {
        comma(input, "around :name, |arguments, context, run| .. { .. }")?;
        let rust = term::parse_rust(input)?;
        let parameters = arity(&rust).unwrap_or(3);
        if !matches!(parameters, 3 | 4) {
            let message = "expected a function with three arguments: the arguments of the step, the \
                           context, and a function that runs the steps. With four, the steps come \
                           before the function";
            return Err(Error::new(rust.span(), message));
        }
        let f = padded(rust, parameters)?;
        let around = match parameters {
            4 => quote! { around_steps },
            _ => quote! { around },
        };
        let entity = Entity::parse(head, input, &AROUND, SIBLINGS)?;
        let text = &name.text;
        Ok(entity
            .build(quote_spanned! {at(f.span())=> ::ash::__private::reactor::#around(#text, #f) }))
    })
}

static BRANCH: Spec =
    Spec { label: "matches?", options: &[&[ALLOW_ASYNC, returns()]], nested: and_steps![] };
static DEFAULT: Spec = Spec { label: "default", ..BRANCH };
static SWITCH: Spec = Spec {
    label: "switch",
    options: &[
        COMMON,
        &[
            taken("on", template),
            ALLOW_ASYNC,
            with("default", default, |steps| {
                quote! { __e = __e.default(#steps); }
            }),
        ],
    ],
    nested: &[
        ("matches?", matches),
        ("argument", super::steps::argument),
        ("guard", super::steps::guard),
        ("where", super::steps::where_),
        super::steps::WAIT_FOR,
    ],
};
fn branch(label: &str, input: ParseStream, spec: &Spec) -> Result<TokenStream> {
    let head = Head::new(util::Name::new(label, input.span()));
    if !input.peek(token::Brace) {
        return Err(input.error(format!("expected `{{` with the steps of `{label}`")));
    }
    let entity = scope::branch(|| Entity::parse_bare(&head, input, spec))?;
    Ok(entity.build(quote! { ::ash::reactor::Nested::new() }))
}
/// `matches? |value| .. { step .. }`
fn matches(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let predicate = function::<1>(input)?;
    let steps = branch("matches?", input, &BRANCH)?;
    Ok(quote_spanned! {at(predicate.span())=> __e = __e.matches(#predicate, #steps); })
}
/// `default { step .. }`
fn default(input: ParseStream) -> Result<TokenStream> {
    branch("default", input, &DEFAULT)
}
/// `switch :name { on result(:x)  matches? |value| .. { .. }  default { .. } }`
pub fn switch(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        let entity = Entity::parse_bare(head, input, &SWITCH)?;
        let Some(on) = entity.take("on") else {
            return Err(Error::new(name.span, "`on` is required, as in `on result(:step)`"));
        };
        let text = &name.text;
        Ok(entity.build(quote! { ::ash::reactor::Switch::new(#text, #on) }))
    })
}
