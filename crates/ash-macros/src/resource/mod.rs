//! `resource!`: everything that ends up in a `ResourceDsl`.

mod actions;
mod fields;

pub use fields::argument_with;

use crate::convert::*;
use crate::entity::{self, Entity, Head, Spec, comma, set, some, taken};
use crate::interface::{self, Host, HostKind};
use crate::term::{self, Term};
use crate::util::at;
use crate::util::{self, Name, peek_key};
use crate::{policy, pub_sub};
use actions::{ACTIONS, CHANGES, PIPELINES, PREPARATIONS, VALIDATIONS, emit_def};
use fields::{AGGREGATES, ATTRIBUTES, CALCULATIONS, IDENTITIES, RELATIONSHIPS};
use proc_macro2::{Group, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Ident, Result, Token, token};

// ------------------------------------------------------------------------------------ Settings

static RESOURCE: Spec = Spec {
    label: "resource",
    options: &[&[
        some("description", "description", string),
        set("labels", "labels", labels),
        some("base_filter", "base_filter", filter_value),
        set("default_context", "default_context", map),
        some("trace_name", "trace_name", string),
        some("short_name", "short_name", name),
        some("plural_name", "plural_name", name),
        set("inspect_private_fields?", "inspect_private_fields", boolean),
        set("hide_inspect_fields", "hide_inspect_fields", names),
        some("show_inspect_fields", "show_inspect_fields", names),
        some(
            "atomic_validation_default_target_attribute",
            "atomic_validation_default_target_attribute",
            name,
        ),
        set("require_primary_key?", "require_primary_key", boolean),
    ]],
    nested: &[],
};
static MULTITENANCY: Spec = Spec {
    label: "multitenancy",
    options: &[&[
        set("strategy", "strategy", multitenancy_strategy),
        some("attribute", "attribute", name),
        set("global?", "global", boolean),
        some("parse_attribute", "parse_attribute", function),
        some("tenant_from_attribute", "tenant_from_attribute", function),
    ]],
    nested: &[],
};
static TEMPORAL: Spec = Spec {
    label: "temporal",
    options: &[&[
        taken("strategy", temporal_strategy),
        set("attribute", "attribute", name),
        some("recorded_at", "recorded_at", name),
    ]],
    nested: &[],
};
fn temporal_strategy(input: ParseStream) -> Result<TokenStream> {
    let term: Term = input.parse()?;
    if !term.is_atom("context") {
        return Err(term.error("expected `:context`, the only strategy"));
    }
    Ok(TokenStream::new())
}

// ------------------------------------------------------------------------------------- Signals

static FROM: Spec = Spec { label: "from", options: &[], nested: &[("on", signal_listener)] };
static SIGNALS_IN: Spec = Spec { label: "signals_in", options: &[], nested: &[("from", from)] };
static LISTENER: Spec = Spec {
    label: "on",
    options: &[&[
        set("action", "action", name),
        set("batch?", "batch", boolean),
        some("argument", "argument", name),
        some("inputs", "inputs", mapping),
        some("read_action", "read_action", name),
        set("args", "args", mapping),
        set("get_by", "get_by", mapping),
        set("delivery", "delivery", delivery),
        some("description", "description", string),
    ]],
    nested: &[],
};
static SIGNALS_OUT: Spec =
    Spec { label: "signals_out", options: &[], nested: &[("emit", signal_out)] };
fn delivery(input: ParseStream) -> Result<TokenStream> {
    let rust = crate::expr::strip_parens(term::parse_implementation(input)?);
    Ok(quote_spanned! {at(rust.span())=> ::std::sync::Arc::new(#rust) })
}
/// `from SignalModule { on :signal, :name }`
fn from(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let module = signals_ref(&input.parse::<syn::Path>()?);
    let entity = Entity::parse(head, input, &FROM, &SIGNALS_IN.names())?;
    let statements = entity.statements();
    Ok(quote! {{
        let __signals = #module;
        #(#statements)*
    }})
}
fn signal_listener(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let signal = name(input)?;
    comma(input, "on :signal, :name")?;
    let name = name(input)?;
    let entity = Entity::parse(head, input, &LISTENER, &FROM.names())?;
    let listener = entity.build(quote! {
        ::ash::resource::SignalListener::new(__signals, #signal, #name)
    });
    Ok(quote! { __e.signal_listeners.push(#listener); })
}
/// `emit :action, SignalModule, :signal`
fn signal_out(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let action = name(input)?;
    comma(input, "emit :action, SignalModule, :signal")?;
    let emit = emit_def(head, input, &SIGNALS_OUT.names())?;
    Ok(quote! { __e.signals_out.push((#action, #emit)); })
}

// ------------------------------------------------------------------------------ The whole thing

/// The sections of `resource!` whose entries go directly into the definition.
static SECTIONS: &[&Spec] = &[
    &RESOURCE,
    &ATTRIBUTES,
    &RELATIONSHIPS,
    &CALCULATIONS,
    &AGGREGATES,
    &IDENTITIES,
    &ACTIONS,
    &CHANGES,
    &PREPARATIONS,
    &VALIDATIONS,
    &PIPELINES,
    &SIGNALS_IN,
    &SIGNALS_OUT,
];
const OTHER_SECTIONS: &[&str] =
    &["code_interface", "multitenancy", "temporal", "policies", "field_policies", "pub_sub"];

/// What is written in front of the sections: `pub Post, domain: Blog;`
pub struct Header {
    pub docs: Option<String>,
    pub attributes: Vec<syn::Attribute>,
    pub visibility: syn::Visibility,
    pub ident: Ident,
}
impl Header {
    /// Parses up to the name.
    pub fn parse(input: ParseStream) -> Result<Self> {
        let (docs, attributes): (Vec<_>, Vec<_>) = input
            .call(syn::Attribute::parse_outer)?
            .into_iter()
            .partition(|attribute| attribute.path().is_ident("doc"));
        let docs = docs
            .iter()
            .filter_map(|attribute| match &attribute.meta {
                syn::Meta::NameValue(syn::MetaNameValue {
                    value: syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(text), .. }),
                    ..
                }) => {
                    let text = text.value();
                    Some(text.strip_prefix(' ').unwrap_or(&text).to_owned())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        Ok(Header {
            docs: (!docs.is_empty()).then(|| docs.join("\n")),
            attributes,
            visibility: input.parse()?,
            ident: input.parse().map_err(|error| {
                Error::new(error.span(), "expected a name, as in `pub Post, domain: Blog;`")
            })?,
        })
    }
    /// Parses `, option: value` up to the `;`. Reports errors, and skips to the end of the header.
    pub fn parse_options(
        input: ParseStream,
        what: &str,
        names: &[&str],
        parse: &mut dyn FnMut(&Head, ParseStream) -> Result<()>,
    ) {
        let mut given = entity::Given::default();
        let mut parse = |head: &Head, input: ParseStream| {
            given.add(&head.name)?;
            parse(head, input)
        };
        let mut header = |input: ParseStream| -> Result<()> {
            entity::parse_options(input, what, names, &[], false, &mut parse)?;
            input.parse::<Option<Token![,]>>()?;
            if input.is_empty() || input.parse::<Option<Token![;]>>()?.is_some() {
                return Ok(());
            }
            let expected = if peek_key(input) { "`,`" } else { "`;` after the header" };
            Err(input.error(format!("expected {expected}")))
        };
        if entity::ok(header(input)).is_none() {
            while !input.is_empty() && !input.peek(Token![;]) && !input.peek2(token::Brace) {
                let _ = input.parse::<proc_macro2::TokenTree>();
            }
        }
    }
    /// The unit struct that everything is attached to.
    pub fn item(&self) -> TokenStream {
        let Header { docs, attributes, visibility, ident } = self;
        let docs = docs.iter();
        quote! {
            #(#[doc = #docs])*
            #(#attributes)*
            #[derive(Clone, Copy, Debug)]
            #[allow(dead_code)]
            #visibility struct #ident;
        }
    }
    /// The default name of the definition.
    pub fn default_name(&self) -> TokenStream {
        let ident = self.ident.to_string();
        quote! { ::std::concat!(::std::module_path!(), "::", #ident) }
    }
}

const HEADER_OPTIONS: &[&str] = &[
    "domain",
    "data_layer",
    "authorizers",
    "notifiers",
    "simple_notifiers",
    "extensions",
    "name",
    "embedded",
    "embedded?",
    "validate_domain_inclusion?",
    "embed_nil_values?",
    "primary_read_warning?",
    "fragments",
];

pub fn expand(input: ParseStream) -> Result<TokenStream> {
    interface::reset();
    let header = Header::parse(input)?;
    let mut statements = vec![];
    let mut name = header.default_name();
    let mut embedded = false;
    let mut domain_path = None;
    let mut fragments = TokenStream::new();
    Header::parse_options(input, "resource", HEADER_OPTIONS, &mut |head, input| {
        let some = |value| quote! { ::std::option::Option::Some(#value) };
        let field = head.name.ident();
        let statement = match head.name.text.as_str() {
            "domain" => {
                let path: syn::Path = input.parse()?;
                let domain = some(util::domain_ref(&path));
                domain_path = Some(path);
                quote! { __e.domain = #domain; }
            }
            "data_layer" if input.peek(Token![:]) && !input.peek(Token![::]) => {
                let term: Term = input.parse()?;
                if !term.is_atom("embedded") {
                    return Err(term.error("expected `:embedded`, or the path of a data layer"));
                }
                embedded = true;
                quote! { __e.embedded = true; }
            }
            "data_layer" => {
                let data_layer = some(module(&term::parse_rust(input)?));
                quote! { __e.data_layer = #data_layer; }
            }
            "authorizers" | "notifiers" | "simple_notifiers" | "extensions" => {
                let modules = modules(input)?;
                quote! { __e.#field = #modules; }
            }
            "name" => {
                let text: syn::Expr = term::parse_rust(input)?;
                name = quote! { #text };
                TokenStream::new()
            }
            "embedded" | "embedded?" => {
                let value: syn::LitBool = input.parse()?;
                embedded = value.value;
                quote! { __e.embedded = #value; }
            }
            "primary_read_warning?" => {
                let value = boolean(input)?;
                quote! { __e.primary_read_warning = #value; }
            }
            "fragments" => {
                fragments = fragments_of(input)?;
                TokenStream::new()
            }
            "embed_nil_values?" => {
                let value = boolean(input)?;
                quote! { __e.embed_nil_values = #value; }
            }
            _ => {
                let value = boolean(input)?;
                quote! { __e.validate_domain_inclusion = #value; }
            }
        };
        statements.push(statement);
        Ok(())
    });
    if let Some(docs) = &header.docs {
        statements.push(quote! {
            __e.description =
                ::std::option::Option::Some(::std::string::String::from(#docs));
        });
    }

    let interfaces = parse_sections(input, &mut statements);
    statements.push(fragments);

    let ident = &header.ident;
    let host = Host {
        path: ident.clone().into(),
        kind: HostKind::Resource { domain: interfaces.domain.clone().or(domain_path) },
        complete: true,
    };
    let functions = interfaces.functions(&host, None);
    let namespaces =
        interface::namespace_items(&host.path, &header.visibility, interfaces.namespaces());
    let item = header.item();
    let label = ident.to_string();
    let as_type = embedded.then(|| {
        quote! {
            impl ::ash::types::AsType for #ident {
                fn type_ref() -> ::ash::TypeRef {
                    static TYPE: ::std::sync::OnceLock<::ash::TypeRef> = ::std::sync::OnceLock::new();
                    TYPE.get_or_init(|| {
                        ::ash::types::embedded::type_for(
                            ::ash::Atom::new(<#ident>::NAME),
                            ::ash::ResourceRef::Lazy(<#ident as ::ash::ResourceModule>::resource),
                        )
                    })
                    .clone()
                }
            }
        }
    });
    let errors = entity::take_errors();
    Ok(quote! {
        #item
        #[allow(dead_code)]
        impl #ident {
            /// The full name of the resource.
            pub const NAME: &'static str = #name;
            /// The definition as written, before it is completed and validated.
            #[doc(hidden)]

            pub fn dsl() -> ::ash::resource::ResourceDsl {
                let mut __dsl = ::ash::resource::ResourceDsl::new(Self::NAME);
                #[allow(unused_variables)]
                let __e = &mut __dsl;
                __e.source = ::std::option::Option::Some(::std::file!());
                __e.line = ::std::option::Option::Some(::std::line!());
                #(#statements)*
                __dsl
            }
        }
        impl ::ash::ResourceModule for #ident {
            fn resource() -> ::ash::Resource {
                static RESOURCE: ::std::sync::OnceLock<::ash::Resource> = ::std::sync::OnceLock::new();
                *RESOURCE.get_or_init(|| {
                    ::ash::resource::unwrap_definition(
                        #label,
                        <Self as ::ash::ResourceModule>::try_resource(),
                    )
                })
            }
            fn try_resource() -> ::ash::Result<::ash::Resource> {
                static RESOURCE: ::std::sync::OnceLock<::ash::Result<::ash::Resource>> =
                    ::std::sync::OnceLock::new();
                RESOURCE.get_or_init(|| <#ident>::dsl().build()).clone()
            }
        }
        #as_type
        #namespaces
        #functions
        #errors
    })
}

/// Parses all sections into statements that change `__e`. Returns the code interfaces.
fn parse_sections(input: ParseStream, statements: &mut Vec<TokenStream>) -> interface::Section {
    let mut interfaces = interface::Section::default();
    let mut seen: Vec<String> = vec![];
    while !input.is_empty() {
        if input.peek(Token![,]) || input.peek(Token![;]) {
            let _ = input.parse::<proc_macro2::TokenTree>();
            continue;
        }
        let Some((section, group)) = parse_section(input) else { break };
        if seen.contains(&section.text) && !["policies", "code_interface"].contains(&&*section.text)
        {
            let message = format!("the section `{}` is given more than once", section.text);
            entity::report(Error::new(section.span, message));
            continue;
        }
        seen.push(section.text.clone());
        match section.text.as_str() {
            "code_interface" => interfaces.parse(&group),
            "policies" => statements.push(policy::policies(&group)),
            "field_policies" => statements.push(policy::field_policies(&group)),
            "pub_sub" => statements.push(pub_sub::section(&section, &group)),
            "multitenancy" => {
                let value = settings(&group, &MULTITENANCY, quote! { Multitenancy });
                statements.push(quote! { __e.multitenancy = #value; });
            }
            "temporal" => {
                let value = settings(&group, &TEMPORAL, quote! { Temporal });
                statements.push(quote! { __e.temporal = #value; });
            }
            text => match SECTIONS.iter().find(|spec| spec.label == text) {
                Some(spec) => {
                    let mut entity = Entity::default();
                    entity.parse_section(&group, spec);
                    let body = entity.statements();
                    // One function per section keeps stack frames small
                    statements.push(quote! {{
                        fn __section(__e: &mut ::ash::resource::ResourceDsl) { #(#body)* }
                        __section(__e);
                    }});
                }
                None => {
                    check_section(&section);
                    let (name, value) = (section.atom(), crate::extension::section(&group));
                    statements.push(quote! { __e.sections.insert(#name, #value); });
                }
            },
        }
    }
    interfaces.finish();
    statements.push(interfaces.definitions());
    if let Some(namespace) = interfaces.namespace.as_ref().map(Name::atom) {
        statements.push(quote! {
            __e.code_interface_namespace = ::std::option::Option::Some(#namespace);
        });
    }
    interfaces
}
/// `fragments: [PostPolicies]`
pub fn fragments_of(input: ParseStream) -> Result<TokenStream> {
    let content;
    syn::bracketed!(content in input);
    let paths = content.parse_terminated(syn::Path::parse_mod_style, Token![,])?.into_iter();
    Ok(quote! { #(<#paths>::extend(__e);)* })
}

/// `pub PostPolicies, of: Post;` and sections: a part of a resource.
pub fn fragment(input: ParseStream) -> Result<TokenStream> {
    interface::reset();
    let header = Header::parse(input)?;
    let mut of: Option<syn::Path> = None;
    Header::parse_options(input, "resource_fragment", &["of"], &mut |_, input| {
        of = Some(input.parse()?);
        Ok(())
    });
    let mut statements = vec![];
    let interfaces = parse_sections(input, &mut statements);
    let (item, ident) = (header.item(), &header.ident);
    let functions = match of {
        Some(path) => {
            let kind = HostKind::Resource { domain: interfaces.domain.clone() };
            let host = Host { path, kind, complete: false };
            let names = interfaces.namespaces();
            let namespaces = interface::namespace_items(&host.path, &header.visibility, names);
            let functions = interfaces.functions(&host, None);
            quote! { #namespaces #functions }
        }
        None => {
            if !interfaces.is_empty() {
                let message = format!("code interfaces need the resource: `{ident}, of: Post;`");
                entity::report(Error::new(ident.span(), message));
            }
            TokenStream::new()
        }
    };
    let errors = entity::take_errors();
    Ok(quote! {
        #item
        impl #ident {
            #[doc(hidden)]
            #[allow(unused_variables)]
            pub fn extend(__e: &mut ::ash::resource::ResourceDsl) { #(#statements)* }
        }
        #functions
        #errors
    })
}

/// Parses `name { .. }`. Reports an error and returns `None` when there is none.
pub fn parse_section(input: ParseStream) -> Option<(Name, Group)> {
    let result = (|| {
        let name: Name = input.parse().map_err(|error| {
            Error::new(error.span(), "expected a section, as in `attributes { .. }`")
        })?;
        if !input.peek(token::Brace) {
            return Err(input.error(format!("expected `{{` after `{}`", name.text)));
        }
        Ok((name, input.parse::<Group>()?))
    })();
    let section = entity::ok(result);
    if section.is_none() {
        // Leftover tokens would be another error
        while !input.is_empty() {
            let _ = input.parse::<proc_macro2::TokenTree>();
        }
    }
    section
}
/// Sections of data layers and extensions can have any name. Reject what looks like a typo.
fn check_section(section: &Name) {
    let known: Vec<&str> =
        SECTIONS.iter().map(|spec| spec.label).chain(OTHER_SECTIONS.iter().copied()).collect();
    if util::suggestion(&section.text, &known).is_some() {
        entity::report(util::unknown("section", section, &known));
    }
}
/// A section that is a single struct with options, as an `Option` of it.
fn settings(group: &Group, spec: &Spec, type_: TokenStream) -> TokenStream {
    let mut entity = Entity::default();
    entity.parse_section(group, spec);
    let value =
        entity.build(quote! { <::ash::resource::#type_ as ::std::default::Default>::default() });
    quote! { ::std::option::Option::Some(#value) }
}
