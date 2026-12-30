//! `reactor!`: steps that depend on each other, as calls of the builders in `ash::reactor`.

mod actions;
mod containers;
mod scope;
mod steps;
mod values;

use crate::convert::*;
use crate::entity::{self, Entity, Head, Spec, taken, with};
use crate::resource::Header;
use crate::term;
use crate::util::at;
use proc_macro2::{Group, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Result, Token};
use values::{SIBLINGS, function, name_of, returns};

/// `name` followed by everything that can be inside of a reactor, a transaction and so on: what is
/// given, and all kinds of steps.
macro_rules! and_steps {
    ($($entity:expr),* $(,)?) => {
        &[
            $($entity,)*
            ("step", $crate::reactor::steps::step),
            ("ash_step", $crate::reactor::steps::step),
            ("collect", $crate::reactor::steps::collect),
            ("debug", $crate::reactor::steps::debug),
            ("template", $crate::reactor::steps::template),
            ("flunk", $crate::reactor::steps::flunk),
            ("compose", $crate::reactor::steps::compose),
            ("recurse", $crate::reactor::steps::recurse),
            ("change", $crate::reactor::actions::change),
            ("load", $crate::reactor::actions::load),
            ("create", $crate::reactor::actions::action),
            ("read", $crate::reactor::actions::action),
            ("read_one", $crate::reactor::actions::action),
            ("get", $crate::reactor::actions::action),
            ("update", $crate::reactor::actions::action),
            ("destroy", $crate::reactor::actions::action),
            ("action", $crate::reactor::actions::action),
            ("bulk_create", $crate::reactor::actions::action),
            ("bulk_update", $crate::reactor::actions::action),
            ("bulk_destroy", $crate::reactor::actions::action),
            ("transaction", $crate::reactor::containers::transaction),
            ("map", $crate::reactor::containers::map),
            ("group", $crate::reactor::containers::group),
            ("around", $crate::reactor::containers::around),
            ("switch", $crate::reactor::containers::switch),
        ]
    };
}
use and_steps;

static REACTOR: Spec = Spec {
    label: "reactor",
    options: &[&[
        with("description", string, |text| quote! { __e = __e.describe(#text); }),
        returns(),
    ]],
    nested: and_steps![("ash", ash), ("input", input), ("middlewares", middlewares)],
};
static ASH: Spec = Spec {
    label: "ash",
    options: &[&[with("default_domain", domain_now, |domain| {
        quote! { __e = ::ash::reactor::BuilderExt::default_domain(__e, #domain); }
    })]],
    nested: &[],
};
static MIDDLEWARES: Spec =
    Spec { label: "middlewares", options: &[], nested: &[("middleware", middleware)] };
static INPUT: Spec = Spec {
    label: "input",
    options: &[&[
        with("description", string, |text| quote! { __e = __e.describe(#text); }),
        with("transform", function::<1>, |f| {
            quote_spanned! {at(f.span())=> __e = ::ash::__private::reactor::transform_input(__e, #f); }
        }),
        with("default", constant, |value| quote! { __e = __e.default(#value); }),
    ]],
    nested: &[],
};

/// A `Domain` expression.
fn domain_now(input: ParseStream) -> Result<TokenStream> {
    let path: syn::Path = input.parse()?;
    Ok(quote! { <#path as ::ash::DomainModule>::try_domain()? })
}
/// A `Value` expression.
fn constant(input: ParseStream) -> Result<TokenStream> {
    Ok(input.parse::<term::Term>()?.value_in(term::Scope::Definition))
}
fn section(input: ParseStream, spec: &Spec) -> Result<TokenStream> {
    let group: Group = input.parse().map_err(|error| {
        syn::Error::new(error.span(), format!("expected `{{` after `{}`", spec.label))
    })?;
    let mut entity = Entity::default();
    entity.parse_section(&group, spec);
    Ok(entity.statements().iter().cloned().collect())
}
fn ash(_: &Head, input: ParseStream) -> Result<TokenStream> {
    section(input, &ASH)
}
fn middlewares(_: &Head, input: ParseStream) -> Result<TokenStream> {
    section(input, &MIDDLEWARES)
}
fn middleware(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let rust = crate::expr::strip_parens(term::parse_implementation(input)?);
    Ok(quote! { __e = __e.middleware(#rust); })
}
fn input(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let name = name_of(input)?;
    scope::declare_input(&name)?;
    let entity = Entity::parse(head, input, &INPUT, SIBLINGS)?;
    let text = &name.text;
    let value = entity.build(quote_spanned! {at(name.span)=>
        ::ash::reactor::Input::<::ash::Value>::new(#text)
    });
    Ok(quote! { __e = __e.input(#value); })
}

/// `pub Register;` and the contents.
pub fn expand(input: ParseStream) -> Result<TokenStream> {
    let header = Header::parse(input)?;
    let mut name = header.default_name();
    Header::parse_options(input, "reactor", &["name"], &mut |_, input| {
        let text: syn::Expr = term::parse_rust(input)?;
        name = quote! { #text };
        Ok(())
    });
    let mut entity = Entity::default();
    if let Some(docs) = &header.docs {
        entity.push(quote! { __e = __e.describe(#docs); });
    }
    while input.peek(Token![;]) {
        input.parse::<Token![;]>()?;
    }
    scope::reactor(|| entity.parse_entries(input, &REACTOR));
    let statements = entity.statements();
    let (item, ident) = (header.item(), &header.ident);
    let errors = entity::take_errors();
    Ok(quote! {
        #item
        #[allow(dead_code)]
        impl #ident {
            /// The full name of the reactor.
            pub const NAME: &'static str = #name;
            /// The definition as written, before it is validated.
            #[doc(hidden)]
            #[allow(unused_mut)]
            pub fn definition() -> ::ash::Result<::ash::reactor::Builder> {
                let mut __e = ::ash::reactor::builder(Self::NAME);
                #(#statements)*
                ::std::result::Result::Ok(__e)
            }
            /// Runs the reactor. The options provide the actor, tenant, tracer, context and
            /// authorization setting for its steps.
            pub fn run(
                inputs: impl ::std::convert::Into<::ash::Map>,
                opts: impl ::std::convert::Into<::ash::Opts>,
            ) -> ::ash::Result<::ash::Value> {
                let reactor = <Self as ::ash::reactor::ReactorModule>::try_reactor()?;
                ::ash::reactor::run(&reactor, inputs, opts)
            }
            /// Runs the reactor with options for the engine, such as the number of threads.
            pub fn run_with(
                inputs: impl ::std::convert::Into<::ash::Map>,
                opts: impl ::std::convert::Into<::ash::Opts>,
                options: &::ash::reactor::Options,
            ) -> ::ash::Result<::ash::Value> {
                let reactor = <Self as ::ash::reactor::ReactorModule>::try_reactor()?;
                ::ash::reactor::run_with(&reactor, inputs, opts, options)
            }
            /// Prepares an execution, which can be resumed when it halts, and undone when it
            /// completed.
            pub fn start(
                inputs: impl ::std::convert::Into<::ash::Map>,
                opts: impl ::std::convert::Into<::ash::Opts>,
            ) -> ::ash::Result<::ash::reactor::Execution<::ash::Value>> {
                let reactor = <Self as ::ash::reactor::ReactorModule>::try_reactor()?;
                ::ash::reactor::start(&reactor, inputs, opts)
            }
        }
        impl ::ash::reactor::ReactorModule for #ident {
            fn try_reactor() -> ::ash::Result<::ash::reactor::Reactor> {
                static REACTOR: ::std::sync::OnceLock<::ash::Result<::ash::reactor::Reactor>> =
                    ::std::sync::OnceLock::new();
                ::ash::__private::reactor::build_once(&REACTOR, Self::NAME, Self::definition)
            }
        }
        impl ::ash::resource::action_impl::IntoActionImpl for #ident {
            fn into_action_impl(
                self,
            ) -> ::std::sync::Arc<dyn ::ash::resource::action_impl::ActionImpl> {
                ::std::sync::Arc::new(::ash::reactor::run_reactor(self))
            }
        }
        #errors
    })
}

/// `Option<Duration>` from milliseconds or `:infinity`.
fn timeout(input: ParseStream) -> Result<TokenStream> {
    let number = steps::number_or_infinity(input)?;
    Ok(quote! { #number.map(::std::time::Duration::from_millis) })
}
static RUN_OPTIONS: Spec = Spec {
    label: "reactor",
    options: &[&[
        taken("async?", boolean),
        with("max_concurrency", integer, |n| quote! { __e = __e.max_concurrency(#n); }),
        with("max_iterations", integer, |n| quote! { __e = __e.max_iterations(#n); }),
        with("timeout", timeout, |n| quote! { __e.timeout = #n; }),
        with("halt_timeout", timeout, |n| quote! { __e.halt_timeout = #n; }),
        with("undo_timeout", timeout, |n| quote! { __e.undo_timeout = #n; }),
    ]],
    nested: &[],
};
/// `reactor(MyReactor, max_concurrency: 4)` after `run`, as an implementation of a generic action.
pub fn run_reactor(input: ParseStream) -> Result<TokenStream> {
    let head = Head { name: input.parse()?, docs: None };
    let content;
    syn::parenthesized!(content in input);
    let rust = crate::expr::strip_parens(term::parse_rust(&content)?);
    let entity = Entity::parse(&head, &content, &RUN_OPTIONS, &[])?;
    content.parse::<Option<Token![,]>>()?;
    if !content.is_empty() {
        return Err(content.error("expected `reactor(MyReactor, max_concurrency: 4)`"));
    }
    let options = entity.build(quote! { ::ash::reactor::Options::new() });
    let options = match entity.take("async?") {
        Some(value) => quote! {{
            let __options = #options;
            if #value { __options } else { __options.max_concurrency(0) }
        }},
        None => options,
    };
    Ok(quote_spanned! {at(head.span())=> ::ash::reactor::run_reactor(#rust).options(#options) })
}
