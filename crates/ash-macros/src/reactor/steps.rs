//! The steps of the engine that do not contain other steps.

use super::values::{SIBLINGS, function, is_function, name_of, names_of, padded, source};
use super::{scope, values};
use crate::convert::*;
use crate::entity::{Entity, Head, Nested, Opt, Spec, comma, has_argument, taken, with};
use crate::expr;
use crate::term::{self, Term};
use crate::util::Name;
use crate::util::at;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Result, Token};

/// What all steps have in common.
pub const COMMON: &[Opt] = &[
    with("description", string, |text| {
        quote! { __e = __e.configure(|__s| __s.describe(#text)); }
    }),
    with("async?", boolean, |value| quote! { __e = __e.configure(|__s| __s.run_async(#value)); }),
];
pub const WAIT_FOR: Nested = ("wait_for", wait_for);
/// The entities of steps that get their arguments as they are.
macro_rules! arguments {
    ($($more:expr),* $(,)?) => {
        &[
            $($more,)*
            ("argument", $crate::reactor::steps::argument),
            ("guard", $crate::reactor::steps::guard),
            ("where", $crate::reactor::steps::where_),
            $crate::reactor::steps::WAIT_FOR,
        ]
    };
}

/// Runs `parse` for a step, and makes a statement that adds the step to `__e`.
pub fn define(
    head: &Head,
    input: ParseStream,
    kind: scope::Kind,
    parse: impl FnOnce(&Name) -> Result<TokenStream>,
) -> Result<TokenStream> {
    let name = name_of(input)?;
    let Some(step) = scope::step(&name, kind, || parse(&name))? else {
        return Ok(TokenStream::new());
    };
    let location = head.locate(input);
    // In a function of its own, because definitions of steps can be long
    Ok(quote! {
        __e = __e.step({
            fn __step() -> ::ash::Result<impl ::ash::reactor::IntoSteps<::ash::Value>> {
                ::std::result::Result::Ok((#step).configure(|mut __e| { #location __e }))
            }
            __step()?
        });
    })
}

fn wait_for(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let names = names_of(input)?;
    names.iter().for_each(scope::use_step);
    let names = names.iter().map(|name| &name.text);
    Ok(quote! { #(__e = __e.wait_for(#names);)* })
}
static ARGUMENT: Spec = Spec {
    label: "argument",
    options: &[&[
        taken("transform", function::<1>),
        with("description", string, |text| quote! { __e = __e.describe(#text); }),
    ]],
    nested: &[],
};
/// The name of an argument, and the parsed rest of it.
fn argument_parts(head: &Head, input: ParseStream) -> Result<(Name, TokenStream, Entity)> {
    let name = name_of(input)?;
    scope::declare_argument(&name)?;
    comma(input, "argument :name, input(:name)")?;
    let template = match input.peek(syn::token::Paren) {
        true => source(input)?,
        false => values::template(input)?,
    };
    let entity = Entity::parse(head, input, &ARGUMENT, SIBLINGS)?;
    let source = match entity.take("transform") {
        Some(f) => quote_spanned! {at(f.span())=> ::ash::__private::reactor::map(#template, #f) },
        None => template,
    };
    Ok((name, source, entity))
}
/// `argument :name, input(:name) { transform |name| .. }`
pub fn argument(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let (name, source, entity) = argument_parts(head, input)?;
    let text = &name.text;
    let argument = entity.build(quote_spanned! {at(name.span)=>
        ::ash::__private::reactor::argument(#text, #source)
    });
    Ok(quote! { __e = __e.configure(|__s| __s.with_argument(#argument)); })
}
/// The argument of a `change` step, which is made available to the change.
pub fn change_argument(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let (name, source, _) = argument_parts(head, input)?;
    let text = &name.text;
    Ok(quote_spanned! {at(name.span)=> __e = __e.argument(#text, #source); })
}
/// `guard |arguments, context| Guard::Continue`
pub fn guard(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let f = function::<2>(input)?;
    Ok(quote_spanned! {at(f.span())=> __e = __e.configure(|__s| __s.guard(#f)); })
}
/// `where |arguments, context| true`
pub fn where_(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let f = function::<2>(input)?;
    Ok(quote_spanned! {at(f.span())=> __e = __e.configure(|__s| __s.when(#f)); })
}

// ------------------------------------------------------------------------------ Step, ash_step

/// `Option<_>` with a number, or `None` for `:infinity`.
pub fn number_or_infinity(input: ParseStream) -> Result<TokenStream> {
    if input.peek(Token![:]) {
        let term: Term = input.parse()?;
        return match term.is_atom("infinity") {
            true => Ok(quote! { ::std::option::Option::None }),
            false => Err(term.error("expected a number or `:infinity`")),
        };
    }
    let number = integer(input)?;
    Ok(quote! { ::std::option::Option::Some(#number) })
}
static STEP: Spec = Spec {
    label: "step",
    options: &[
        COMMON,
        &[
            taken("run", function::<2>),
            with("compensate", function::<3>, |f| {
                quote_spanned! {at(f.span())=> __e = ::ash::__private::reactor::compensate(__e, #f); }
            }),
            with("undo", function::<3>, |f| {
                quote_spanned! {at(f.span())=> __e = ::ash::__private::reactor::undo(__e, #f); }
            }),
            with(
                "backoff",
                function::<3>,
                |f| quote_spanned! {at(f.span())=> __e = __e.backoff(#f); },
            ),
            with("max_retries", number_or_infinity, |n| quote! { __e.max_retries = #n; }),
            with("transform", function::<1>, |f| {
                quote_spanned! {at(f.span())=> __e = ::ash::__private::reactor::transform_all(__e, #f); }
            }),
        ],
    ],
    nested: arguments![],
};
/// `step :name { run |arguments, context| .. }`, or `step :name, MyStep { .. }`. The same for
/// `ash_step`.
pub fn step(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let is_ash = head.name.text == "ash_step";
    define(head, input, scope::Kind::Other, |name| {
        let mut run = None;
        let mut implementation = None;
        if has_argument(input) {
            input.parse::<Token![,]>()?;
            let rust = term::parse_implementation(input)?;
            match is_function(&rust) {
                true => run = Some(padded(rust, 2)?),
                false => implementation = Some(expr::strip_parens(rust)),
            }
        }
        let entity = Entity::parse(head, input, &STEP, SIBLINGS)?;
        let error = |message: &str| Err(Error::new(name.span, message));
        let given = entity.take("run");
        if run.is_some() && given.is_some() {
            return error("Step has two run functions");
        }
        let text = &name.text;
        let constructor = match (implementation, run.as_ref().or(given)) {
            (None, None) => return error("Step has no implementation"),
            (Some(_), Some(_)) => {
                return error("Step has both an implementation module and a run function");
            }
            (Some(_), None) if entity.has("compensate") => {
                return error("Step has both an implementation module and a compensate function");
            }
            (Some(_), None) if entity.has("undo") => {
                return error("Step has both an implementation module and a undo function");
            }
            (Some(_), None) if entity.has("backoff") => {
                return error("Step has both an implementation module and a backoff function");
            }
            (Some(rust), None) => {
                let constructor = match is_ash {
                    true => quote! { ::ash::reactor::ash_step_with },
                    false => quote! { ::ash::reactor::Step::<::ash::Value>::with_impl },
                };
                quote_spanned! {at(rust.span())=> #constructor(#text, #rust) }
            }
            (None, Some(run)) => {
                let function = if is_ash { "ash_step" } else { "step" };
                let function = syn::Ident::new(function, at(run.span()));
                quote_spanned! {at(run.span())=> ::ash::__private::reactor::#function(#text, #run) }
            }
        };
        Ok(entity.build(constructor))
    })
}

// ------------------------------------------------------------------------------------- Helpers

static COLLECT: Spec = Spec {
    label: "collect",
    options: &[
        COMMON,
        &[with("transform", function::<1>, |f| {
            quote_spanned! {at(f.span())=> __e = ::ash::__private::reactor::transform_all(__e, #f); }
        })],
    ],
    nested: arguments![],
};
/// `collect :name { argument .. }`
pub fn collect(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        let entity = Entity::parse(head, input, &COLLECT, SIBLINGS)?;
        let text = &name.text;
        Ok(entity.build(quote! { ::ash::reactor::collect::<::ash::Value>(#text) }))
    })
}
static DEBUG: Spec =
    Spec { label: "debug", options: &[COMMON, &[taken("level", log_level)]], nested: arguments![] };
/// `debug :name { argument ..  level :info }`
pub fn debug(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        let entity = Entity::parse(head, input, &DEBUG, SIBLINGS)?;
        let default = quote! { ::ash::config::LogLevel::Debug };
        let (text, level) = (&name.text, entity.take("level").unwrap_or(&default));
        Ok(entity.build(quote! { ::ash::__private::reactor::debug(#text, #level) }))
    })
}
fn text(input: ParseStream) -> Result<TokenStream> {
    match input.parse::<Term>()? {
        Term::Str(text) => Ok(quote! { #text }),
        other => Err(other.error("expected a text, as in `\"Hello {name}!\"`")),
    }
}
static TEMPLATE: Spec = Spec {
    label: "template",
    options: &[COMMON, &[taken("template", text)]],
    nested: arguments![],
};
/// `template :name { argument :user, input(:user)  template "Hello {user.name}!" }`
pub fn template(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        let entity = Entity::parse(head, input, &TEMPLATE, SIBLINGS)?;
        let Some(text) = entity.take("template") else {
            let message = "`template` is required, as in `template \"Hello {name}!\"`";
            return Err(Error::new(name.span, message));
        };
        scope::check_placeholders(&syn::parse2(text.clone())?)?;
        let name = &name.text;
        Ok(entity.build(quote! { ::ash::reactor::template(#name, #text) }))
    })
}
static FLUNK: Spec = Spec { label: "flunk", options: &[COMMON], nested: arguments![] };
/// `flunk :name, "There is no {what}" { argument .. }`
pub fn flunk(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        comma(input, "flunk :name, \"message\"")?;
        let text = &name.text;
        let message = match values::peek_template(input) {
            true => Err(values::template(input)?),
            false => Ok(self::text(input)?),
        };
        let entity = Entity::parse(head, input, &FLUNK, SIBLINGS)?;
        Ok(entity.build(match message {
            Ok(message) => {
                scope::check_placeholders(&syn::parse2(message.clone())?)?;
                quote! { ::ash::reactor::flunk::<::ash::Value>(#text, #message) }
            }
            Err(source) => quote! { ::ash::__private::reactor::flunk_with(#text, #source) },
        }))
    })
}

// ------------------------------------------------------------------------------ Other reactors

fn other_reactor(
    head: &Head,
    input: ParseStream,
    spec: &Spec,
    check: fn(&Name, &Entity) -> Result<()>,
) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        comma(input, &format!("{} :name, MyReactor", spec.label))?;
        let rust = expr::strip_parens(term::parse_rust(input)?);
        let entity = Entity::parse(head, input, spec, SIBLINGS)?;
        check(name, &entity)?;
        let (text, function) = (&name.text, head.name.ident());
        Ok(entity.build(quote_spanned! {at(rust.span())=>
            ::ash::__private::reactor::#function(#text, #rust)?
        }))
    })
}
static COMPOSE: Spec = Spec {
    label: "compose",
    options: &[
        COMMON,
        &[
            with("support_undo?", boolean, |value| quote! { __e = __e.support_undo(#value); }),
            with("allow_async?", boolean, |value| quote! { __e = __e.allow_async(#value); }),
        ],
    ],
    nested: arguments![],
};
/// `compose :name, OtherReactor { argument :input, .. }`
pub fn compose(head: &Head, input: ParseStream) -> Result<TokenStream> {
    other_reactor(head, input, &COMPOSE, |_, _| Ok(()))
}
static RECURSE: Spec = Spec {
    label: "recurse",
    options: &[
        COMMON,
        &[
            with("max_iterations", integer, |n| quote! { __e = __e.max_iterations(#n); }),
            with(
                "exit_condition",
                function::<1>,
                |f| quote_spanned! {at(f.span())=> __e = __e.exit_when(#f); },
            ),
        ],
    ],
    nested: arguments![],
};
/// `recurse :name, OtherReactor { argument ..  exit_condition |result| .. }`
pub fn recurse(head: &Head, input: ParseStream) -> Result<TokenStream> {
    other_reactor(head, input, &RECURSE, |name, entity| {
        if entity.has("max_iterations") || entity.has("exit_condition") {
            return Ok(());
        }
        let message = "`max_iterations` or `exit_condition` is required";
        Err(Error::new(name.span, message))
    })
}
