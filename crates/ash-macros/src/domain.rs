//! `domain!`.

use crate::convert::*;
use crate::entity::{self, Entity, Head, Spec, set, some};
use crate::interface::{self, Host, HostKind, Section};
use crate::policy;
use crate::resource::{Header, fragments_of, parse_section};
use crate::util::{self, resource_ref};
use proc_macro2::{Group, TokenStream};
use quote::quote;
use syn::parse::ParseStream;
use syn::{Error, Result, Token};

static DOMAIN: Spec = Spec {
    label: "domain",
    options: &[&[
        some("description", "description", string),
        set("labels", "labels", labels),
        some("short_name", "short_name", name),
    ]],
    nested: &[],
};
static EXECUTION: Spec = Spec {
    label: "execution",
    options: &[&[set("timeout", "timeout", timeout), some("trace_name", "trace_name", string)]],
    nested: &[],
};
static AUTHORIZATION: Spec = Spec {
    label: "authorization",
    options: &[&[
        set("require_actor?", "require_actor", boolean),
        set("authorize", "authorize", authorize_when),
    ]],
    nested: &[],
};
const SECTIONS: &[&str] =
    &["domain", "resources", "execution", "authorization", "policies", "field_policies"];
const RESOURCES: &[&str] = &["resource", "allow", "allow_unregistered?"];

/// The `resources` section: statements, and the resources with their interfaces.
#[derive(Default)]
struct Resources {
    statements: Vec<TokenStream>,
    references: Vec<(syn::Path, Section)>,
}
impl Resources {
    fn parse(&mut self, group: &Group) {
        entity::parse_block(group, "entry of `resources`", RESOURCES, &mut |head, input| {
            self.entry(head, input)
        });
    }
    /// The functions of the code interfaces, on the domain.
    fn functions(&self, path: syn::Path, visibility: &syn::Visibility) -> TokenStream {
        let host = Host { path, kind: HostKind::Domain, complete: false };
        let names = self.references.iter().flat_map(|(_, section)| section.namespaces()).collect();
        let namespaces = interface::namespace_items(&host.path, visibility, names);
        let functions =
            self.references.iter().map(|(path, section)| section.functions(&host, Some(path)));
        quote! { #namespaces #(#functions)* }
    }
    fn entry(&mut self, head: &Head, input: ParseStream) -> Result<()> {
        match head.name.text.as_str() {
            "allow" => {
                let allow = function(input)?;
                self.statements.push(quote! { __e.allow = ::std::option::Option::Some(#allow); });
            }
            "allow_unregistered?" => {
                let value = boolean(input)?;
                self.statements.push(quote! { __e.allow_unregistered = #value; });
            }
            _ => {
                let path: syn::Path = input.parse()?;
                let section = interface::parse_reference(head, input, RESOURCES)?;
                let resource = resource_ref(&path);
                let definitions = section.definitions();
                let namespace = section.namespace.as_ref().map(|namespace| {
                    let namespace = namespace.atom();
                    quote! { __e.namespace = ::std::option::Option::Some(#namespace); }
                });
                self.statements.push(quote! {
                    __e.resources.push({
                        #[allow(unused_mut)]
                        let mut __e = ::ash::domain::ResourceReference::new(#resource);
                        #namespace
                        #definitions
                        __e
                    });
                });
                self.references.push((path, section));
            }
        }
        Ok(())
    }
}

const HEADER_OPTIONS: &[&str] =
    &["name", "extensions", "authorizers", "validate_config_inclusion?", "fragments"];

pub fn expand(input: ParseStream) -> Result<TokenStream> {
    interface::reset();
    let header = Header::parse(input)?;
    let mut statements = vec![];
    let mut name = header.default_name();
    let mut fragments = TokenStream::new();
    Header::parse_options(input, "domain", HEADER_OPTIONS, &mut |head, input| {
        statements.push(match head.name.text.as_str() {
            "name" => {
                let text = crate::term::parse_rust(input)?;
                name = quote! { #text };
                TokenStream::new()
            }
            "fragments" => {
                fragments = fragments_of(input)?;
                TokenStream::new()
            }
            "extensions" | "authorizers" => {
                let field = head.name.ident();
                let modules = modules(input)?;
                quote! { __e.#field = #modules; }
            }
            _ => {
                let value = boolean(input)?;
                quote! { __e.validate_config_inclusion = #value; }
            }
        });
        Ok(())
    });
    if let Some(docs) = &header.docs {
        statements.push(quote! {
            __e.description =
                ::std::option::Option::Some(::std::string::String::from(#docs));
        });
    }

    let resources = parse_sections(input, &mut statements);
    statements.push(fragments);

    let ident = &header.ident;
    let functions = resources.functions(ident.clone().into(), &header.visibility);
    let item = header.item();
    let label = ident.to_string();
    let errors = entity::take_errors();
    Ok(quote! {
        #item
        #[allow(dead_code)]
        impl #ident {
            /// The full name of the domain.
            pub const NAME: &'static str = #name;
            /// The definition as written, before it is validated.
            #[doc(hidden)]

            pub fn dsl() -> ::ash::domain::DomainDsl {
                let mut __dsl = ::ash::domain::DomainDsl::new(Self::NAME);
                #[allow(unused_variables)]
                let __e = &mut __dsl;
                __e.source = ::std::option::Option::Some(::std::file!());
                #(#statements)*
                __dsl
            }
        }
        impl ::ash::DomainModule for #ident {
            fn domain() -> ::ash::Domain {
                static DOMAIN: ::std::sync::OnceLock<::ash::Domain> = ::std::sync::OnceLock::new();
                *DOMAIN.get_or_init(|| {
                    ::ash::resource::unwrap_definition(
                        #label,
                        <Self as ::ash::DomainModule>::try_domain(),
                    )
                })
            }
            fn try_domain() -> ::ash::Result<::ash::Domain> {
                static DOMAIN: ::std::sync::OnceLock<::ash::Result<::ash::Domain>> =
                    ::std::sync::OnceLock::new();
                DOMAIN.get_or_init(|| <#ident>::dsl().build()).clone()
            }
        }
        #functions
        #errors
    })
}

/// Parses all sections into statements that change `__e`.
fn parse_sections(input: ParseStream, statements: &mut Vec<TokenStream>) -> Resources {
    let mut resources = Resources::default();
    let mut seen: Vec<String> = vec![];
    while !input.is_empty() {
        if input.peek(Token![,]) || input.peek(Token![;]) {
            let _ = input.parse::<proc_macro2::TokenTree>();
            continue;
        }
        let Some((section, group)) = parse_section(input) else { break };
        if seen.contains(&section.text) && !matches!(&*section.text, "resources" | "policies") {
            let message = format!("the section `{}` is given more than once", section.text);
            entity::report(Error::new(section.span, message));
            continue;
        }
        seen.push(section.text.clone());
        let mut plain = |spec: &Spec| {
            let mut entity = Entity::default();
            entity.parse_section(&group, spec);
            statements.extend(entity.statements().iter().cloned());
        };
        match section.text.as_str() {
            "domain" => plain(&DOMAIN),
            "execution" => plain(&EXECUTION),
            "authorization" => plain(&AUTHORIZATION),
            "resources" => resources.parse(&group),
            "policies" => statements.push(policy::policies(&group)),
            "field_policies" => statements.push(policy::field_policies(&group)),
            text => {
                if util::suggestion(text, SECTIONS).is_some() {
                    entity::report(util::unknown("section", &section, SECTIONS));
                }
                let (name, value) = (section.atom(), crate::extension::section(&group));
                statements.push(quote! { __e.sections.insert(#name, #value); });
            }
        }
    }
    statements.append(&mut resources.statements);
    resources
}
/// `pub BlogPosts, of: Blog;` and sections: a part of a domain.
pub fn fragment(input: ParseStream) -> Result<TokenStream> {
    interface::reset();
    let header = Header::parse(input)?;
    let mut of: Option<syn::Path> = None;
    Header::parse_options(input, "domain_fragment", &["of"], &mut |_, input| {
        of = Some(input.parse()?);
        Ok(())
    });
    let mut statements = vec![];
    let resources = parse_sections(input, &mut statements);
    let (item, ident) = (header.item(), &header.ident);
    let functions = match of {
        Some(path) => resources.functions(path, &header.visibility),
        None => {
            if resources.references.iter().any(|(_, section)| !section.is_empty()) {
                let message = format!("code interfaces need the domain: `{ident}, of: Blog;`");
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
            pub fn extend(__e: &mut ::ash::domain::DomainDsl) { #(#statements)* }
        }
        #functions
        #errors
    })
}
