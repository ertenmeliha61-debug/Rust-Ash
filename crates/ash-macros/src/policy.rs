//! The `policies` and `field_policies` sections.

use crate::builtins::Kind;
use crate::convert::*;
use crate::entity::{Entity, Head, Nested, Opt, Spec, set, some, taken};
use crate::term::{self, Item, Term};
use crate::util;
use crate::util::at;
use proc_macro2::{Group, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Ident, Result, Token, token};

static CHECKS: &[Nested] = &[
    ("authorize_if", check),
    ("forbid_if", check),
    ("authorize_unless", check),
    ("forbid_unless", check),
];
static CHECK: Spec =
    Spec { label: "check", options: &[&[some("name", "name", string)]], nested: &[] };
static POLICY_OPTIONS: &[Opt] = &[
    taken("condition", conditions),
    some("description", "description", string),
    some("access_type", "access_type", access_type),
    some("error_message", "error_message", error_message),
];
static POLICY: Spec = Spec { label: "policy", options: &[POLICY_OPTIONS], nested: CHECKS };
static BYPASS: Spec = Spec { label: "bypass", options: &[POLICY_OPTIONS], nested: CHECKS };
static GROUP: Spec = Spec {
    label: "policy_group",
    options: &[&[taken("condition", conditions)]],
    nested: &[("policy", policy), ("bypass", policy), ("policy_group", policy_group)],
};
static POLICIES: Spec = Spec {
    label: "policies",
    options: &[&[set("default_access_type", "default_access_type", access_type)]],
    nested: &[("policy", policy), ("bypass", policy), ("policy_group", policy_group)],
};
static FIELD_POLICY: Spec = Spec {
    label: "field_policy",
    options: &[&[taken("condition", conditions), some("description", "description", string)]],
    nested: CHECKS,
};
static FIELD_POLICIES: Spec = Spec {
    label: "field_policies",
    options: &[&[some("private_fields", "private_fields", private_fields)]],
    nested: &[("field_policy", field_policy), ("field_policy_bypass", field_policy)],
};

/// A statement that fills in `__e.policies`.
pub fn policies(group: &Group) -> TokenStream {
    section(group, &POLICIES)
}
pub fn field_policies(group: &Group) -> TokenStream {
    section(group, &FIELD_POLICIES)
}
fn section(group: &Group, spec: &Spec) -> TokenStream {
    let mut entity = Entity::default();
    entity.parse_section(group, spec);
    let statements = entity.statements();
    quote! {{
        fn __section(__e: &mut ::ash::policy::PoliciesDsl) { #(#statements)* }
        __section(&mut __e.policies);
    }}
}

fn check(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let check = Kind::Check.parse_shared(input)?;
    let entity = Entity::parse(head, input, &CHECK, &POLICY.names())?;
    let effect = match head.name.text.as_str() {
        "authorize_if" => "AuthorizeIf",
        "forbid_if" => "ForbidIf",
        "authorize_unless" => "AuthorizeUnless",
        _ => "ForbidUnless",
    };
    let effect = Ident::new(effect, head.span());
    let check = entity.build(quote! {
        ::ash::policy::PolicyCheck::new(::ash::policy::Effect::#effect, #check)
    });
    Ok(quote! { __e.checks.push(#check); })
}
fn conditions(input: ParseStream) -> Result<TokenStream> {
    Kind::Check.parse_list(input)
}
/// The condition after the name, if there is one: `policy { .. }` always applies.
fn condition(input: ParseStream) -> Result<Option<TokenStream>> {
    if input.peek(token::Brace) { Ok(None) } else { conditions(input).map(Some) }
}
fn condition_of(
    head: &Head,
    argument: Option<TokenStream>,
    entity: &Entity,
) -> Result<TokenStream> {
    match (argument, entity.take("condition")) {
        (Some(_), Some(_)) => Err(Error::new(head.span(), "the condition is given more than once")),
        (Some(condition), None) => Ok(condition),
        (None, Some(condition)) => Ok(condition.clone()),
        (None, None) => Ok(quote! { ::std::vec![] }),
    }
}
fn policy(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let bypass = head.name.text == "bypass";
    let argument = condition(input)?;
    let spec = if bypass { &BYPASS } else { &POLICY };
    let mut entity = Entity::parse(head, input, spec, &POLICIES.names())?;
    entity.push(head.locate(input));
    let condition = condition_of(head, argument, &entity)?;
    let constructor = Ident::new(if bypass { "bypass" } else { "new" }, head.span());
    let policy = entity.build(quote! { ::ash::policy::Policy::#constructor(#condition) });
    Ok(quote! { __e.entries.push(::ash::policy::PolicyEntry::Policy(#policy)); })
}
fn policy_group(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let argument = condition(input)?;
    let entity = Entity::parse(head, input, &GROUP, &POLICIES.names())?;
    let condition = condition_of(head, argument, &entity)?;
    let group = entity.build(quote! {
        ::ash::policy::PolicyGroup { condition: #condition, entries: ::std::vec![] }
    });
    Ok(quote! { __e.entries.push(::ash::policy::PolicyEntry::Group(#group)); })
}
/// Text, or a function of the subject and the context.
fn error_message(input: ParseStream) -> Result<TokenStream> {
    let path = quote! { ::ash::policy::ErrorMessage };
    if input.peek(syn::LitStr) {
        let text = string(input)?;
        return Ok(quote! { #path::Text(#text) });
    }
    let rust = term::parse_rust(input)?;
    Ok(match term::function(&rust) {
        Some(_) => quote_spanned! {at(rust.span())=> #path::function(#rust) },
        None => {
            quote_spanned! {at(rust.span())=> #path::Text(::ash::__private::to::<::std::string::String>(#rust)) }
        }
    })
}
/// `:score`, `[:a, :b]`, `:*` or `[:*, except: [:a]]`
fn field_selection(input: ParseStream) -> Result<TokenStream> {
    let path = quote! { ::ash::policy::FieldSelection };
    let term: Term = input.parse()?;
    if let Term::All(_) = term {
        return Ok(quote! { #path::All });
    }
    if let Term::List(items, _) = &term
        && let [Item::Term(Term::All(_)), rest @ ..] = &items[..]
    {
        return match rest {
            [] => Ok(quote! { #path::All }),
            [Item::Pair(name, except)] if name.text == "except" => {
                let names = except.names()?;
                Ok(quote! { #path::AllExcept(#names) })
            }
            [Item::Pair(name, _)] => Err(util::unknown("option", name, &["except"])),
            _ => Err(term.error("`:*` can not be combined with other fields")),
        };
    }
    let names = term.names()?;
    Ok(quote! { #path::Fields(#names) })
}
fn field_policy(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let bypass = head.name.text == "field_policy_bypass";
    let fields = field_selection(input)?;
    let mut argument = None;
    if crate::entity::has_argument(input) {
        input.parse::<Token![,]>()?;
        argument = condition(input)?;
    }
    let entity = Entity::parse(head, input, &FIELD_POLICY, &FIELD_POLICIES.names())?;
    let condition = condition_of(head, argument, &entity)?;
    let policy = entity.build(quote! {
        ::ash::policy::FieldPolicy {
            fields: #fields,
            condition: #condition,
            checks: ::std::vec![],
            bypass: #bypass,
            description: ::std::option::Option::None,
        }
    });
    Ok(quote! { __e.field_policies.push(#policy); })
}
