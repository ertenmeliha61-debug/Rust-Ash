//! `enum_type!`, `new_type!`, `typed_struct!` and `signals!`.

use crate::convert::*;
use crate::entity::{self, Entity, Head, Spec, comma, set, some};
use crate::resource::{Header, argument_with};
use crate::term::{self, Item, Scope, Term};
use crate::util::{self, Name};
use proc_macro2::{Group, TokenStream};
use quote::quote;
use syn::parse::ParseStream;
use syn::{Error, Result, Token, token};

/// The struct, its name, and an `AsType` that makes the type once.
fn type_item(header: &Header, name: &TokenStream, type_: TokenStream) -> TokenStream {
    let item = header.item();
    let ident = &header.ident;
    quote! {
        #item
        #[allow(dead_code)]
        impl #ident {
            /// The full name of the type.
            pub const NAME: &'static str = #name;
        }
        impl ::ash::types::AsType for #ident {
            fn type_ref() -> ::ash::TypeRef {
                static TYPE: ::std::sync::OnceLock<::ash::TypeRef> = ::std::sync::OnceLock::new();
                TYPE.get_or_init(|| ::ash::__private::define_type(#type_)).clone()
            }
        }
        impl ::std::convert::From<#ident> for ::ash::TypeRef {
            fn from(_: #ident) -> ::ash::TypeRef {
                <#ident as ::ash::types::AsType>::type_ref()
            }
        }
    }
}
/// `pub Name, option: value`, up to the braces or the end.
fn parse_header(
    input: ParseStream,
    what: &str,
    names: &[&str],
    parse: &mut dyn FnMut(&Head, ParseStream) -> Result<()>,
) -> Result<(Header, TokenStream)> {
    let header = Header::parse(input)?;
    let mut name = header.default_name();
    let all: Vec<&str> = names.iter().copied().chain(["name"]).collect();
    while input.peek(Token![,]) {
        input.parse::<Token![,]>()?;
        if input.is_empty() {
            break;
        }
        let key: Name = input.parse()?;
        if !all.contains(&key.text.as_str()) {
            return Err(util::unknown(&format!("option of {what}"), &key, &all));
        }
        input.parse::<Token![:]>()?;
        if key.text == "name" {
            let text = term::parse_rust(input)?;
            name = quote! { #text };
        } else {
            parse(&Head::new(key), input)?;
        }
    }
    if input.peek(Token![;]) {
        input.parse::<Token![;]>()?;
    }
    Ok((header, name))
}
fn parse_braces(input: ParseStream, example: &str) -> Result<Group> {
    if !input.peek(token::Brace) {
        return Err(input.error(format!("expected `{example}`")));
    }
    let group = input.parse()?;
    if !input.is_empty() {
        return Err(input.error("unexpected token"));
    }
    Ok(group)
}

/// `pub Status { :draft, published: "Visible to everyone", archived: [label: "Old"] }`
pub fn enum_type(input: ParseStream) -> Result<TokenStream> {
    let (header, name) = parse_header(input, "enum_type", &[], &mut |_, _| Ok(()))?;
    let group = parse_braces(input, "pub Name { :value, other: \"description\" }")?;
    let mut values = vec![];
    entity::parse_group(&group, |input| {
        while !input.is_empty() {
            values.push(enum_value(input)?);
            while input.peek(Token![,]) || input.peek(Token![;]) {
                input.parse::<proc_macro2::TokenTree>()?;
            }
        }
        Ok(())
    });
    let ident = &header.ident;
    let item = type_item(
        &header,
        &name,
        quote! {
            ::ash::types::enums::EnumDef {
                name: ::ash::Atom::new(<#ident>::NAME),
                values: ::std::vec![#(#values),*],
            }
            .into_type()
        },
    );
    let errors = entity::take_errors();
    Ok(quote! {
        #item
        #[allow(dead_code)]
        impl #ident {
            /// The values, in the order they were declared.
            pub fn values() -> ::std::vec::Vec<::ash::Value> {
                ::ash::__private::enum_values(&<#ident as ::ash::types::AsType>::type_ref())
            }
            /// Finds the value for an input.
            pub fn match_value(
                input: impl ::std::convert::Into<::ash::Value>,
            ) -> ::std::option::Option<::ash::Value> {
                ::ash::__private::enum_match(
                    &<#ident as ::ash::types::AsType>::type_ref(),
                    input.into(),
                )
            }
            /// The label of a value.
            pub fn label(
                value: impl ::std::convert::Into<::ash::Value>,
            ) -> ::std::option::Option<::std::string::String> {
                ::ash::__private::enum_label(
                    &<#ident as ::ash::types::AsType>::type_ref(),
                    value.into(),
                )
            }
            /// The description of a value.
            pub fn description(
                value: impl ::std::convert::Into<::ash::Value>,
            ) -> ::std::option::Option<::std::string::String> {
                ::ash::__private::enum_description(
                    &<#ident as ::ash::types::AsType>::type_ref(),
                    value.into(),
                )
            }
        }
        #errors
    })
}
fn enum_value(input: ParseStream) -> Result<TokenStream> {
    let docs = entity::parse_docs(input)?;
    let quoted = input.peek(syn::LitStr);
    let (value, details) = match input.parse::<Item>()? {
        Item::Term(term @ (Term::Atom(_) | Term::Str(_))) => (term.value(), None),
        Item::Term(term) => return Err(term.error("expected `:value` or `value: \"description\"`")),
        Item::Pair(name, details) => {
            let value = if quoted {
                Term::Str(syn::LitStr::new(&name.text, name.span))
            } else {
                Term::Atom(name)
            };
            (value.value(), Some(details))
        }
    };
    let (mut label, mut description) = (None, docs.map(|docs| quote! { #docs }));
    let mut labels = quote! { ::ash::Labels::default() };
    match details {
        None | Some(Term::Nil(_)) => {}
        Some(Term::Str(text)) => description = Some(quote! { #text }),
        Some(Term::List(items, span)) => {
            for item in items {
                match item {
                    Item::Pair(name, Term::Str(text)) if name.text == "label" => {
                        label = Some(quote! { #text });
                    }
                    Item::Pair(name, Term::Str(text)) if name.text == "description" => {
                        description = Some(quote! { #text });
                    }
                    Item::Pair(name, Term::List(items, _)) if name.text == "labels" => {
                        labels = crate::convert::labels_of(&items)?;
                    }
                    Item::Pair(name, _) => {
                        let known = ["label", "labels", "description"];
                        return Err(util::unknown("detail", &name, &known));
                    }
                    Item::Term(_) => {
                        return Err(Error::new(
                            span,
                            "expected `[label: \"..\", description: \"..\"]`",
                        ));
                    }
                }
            }
        }
        Some(other) => return Err(other.error("expected a description")),
    }
    let option = |text: Option<TokenStream>| match text {
        Some(text) => {
            quote! { ::std::option::Option::Some(::std::string::String::from(#text)) }
        }
        None => quote! { ::std::option::Option::None },
    };
    let (label, description) = (option(label), option(description));
    Ok(quote! {
        ::ash::types::enums::EnumValue {
            value: #value, label: #label, labels: #labels, description: #description
        }
    })
}

/// `pub Email, subtype_of: :string, constraints: [match: r"@"]`
pub fn new_type(input: ParseStream) -> Result<TokenStream> {
    let (mut subtype, mut limits, mut lazy) =
        (None, quote! { ::ash::Keyword::new() }, quote! { false });
    let (header, name) = parse_header(
        input,
        "new_type",
        &["subtype_of", "constraints", "lazy_init?"],
        &mut |head, input| {
            match head.name.text.as_str() {
                "subtype_of" => subtype = Some(type_ref(input)?),
                "constraints" => limits = constraints(input)?,
                _ => lazy = boolean(input)?,
            }
            Ok(())
        },
    )?;
    if !input.is_empty() {
        return Err(input.error("unexpected token"));
    }
    let subtype = subtype.ok_or_else(|| {
        Error::new(header.ident.span(), "`subtype_of` is required, as in `subtype_of: :string`")
    })?;
    let ident = &header.ident;
    let item = type_item(
        &header,
        &name,
        quote! {
            ::ash::TypeRef::from_dynamic(
                ::ash::types::new_type::NewTypeDef {
                    name: ::ash::Atom::new(<#ident>::NAME),
                    subtype_of: || #subtype,
                    constraints: || #limits,
                    lazy_init: #lazy,
                }
                .into_type(),
            )
        },
    );
    let errors = entity::take_errors();
    Ok(quote! { #item #errors })
}

static FIELD: Spec = Spec {
    label: "field",
    options: &[&[
        set("labels", "labels", labels),
        some("default", "default", default_value),
        some("description", "description", string),
        set("constraints", "constraints", constraints),
        set("allow_nil?", "allow_nil", boolean),
    ]],
    nested: &[],
};
static TYPED_STRUCT: Spec =
    Spec { label: "typed_struct", options: &[], nested: &[("field", field)] };
fn field(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let name = name(input)?;
    comma(input, "field :name, :type")?;
    let type_ = type_ref(input)?;
    let entity = Entity::parse(head, input, &FIELD, &TYPED_STRUCT.names())?;
    let field = entity.build(quote! { ::ash::types::TypedStructField::new(#name, #type_) });
    Ok(quote! { __e.push(#field); })
}
/// `pub Money { field :amount, :decimal  field :currency, :string, default: "EUR" }`
pub fn typed_struct(input: ParseStream) -> Result<TokenStream> {
    let (header, name) = parse_header(input, "typed_struct", &[], &mut |_, _| Ok(()))?;
    let group = parse_braces(input, "pub Name { field :name, :type }")?;
    let mut entity = Entity::default();
    entity.parse_section(&group, &TYPED_STRUCT);
    let fields = entity.build(quote! { ::std::vec::Vec::new() });
    let ident = &header.ident;
    let item = type_item(&header, &name, quote! { <#ident>::definition().clone().into_type() });
    let errors = entity::take_errors();
    Ok(quote! {
        #item
        #[allow(dead_code)]
        impl #ident {
            #[doc(hidden)]
            pub fn definition() -> &'static ::ash::types::TypedStructDef {
                static DEFINITION: ::std::sync::OnceLock<::ash::types::TypedStructDef> =
                    ::std::sync::OnceLock::new();
                DEFINITION.get_or_init(|| ::ash::types::TypedStructDef {
                    name: ::ash::Atom::new(Self::NAME),
                    fields: #fields,
                })
            }
            /// Casts and validates the fields, and fills in defaults.
            #[allow(clippy::new_ret_no_self)]
            pub fn new(
                input: impl ::std::convert::Into<::ash::Map>,
            ) -> ::ash::Result<::ash::value::StructValue> {
                Self::definition().new_value(input.into())
            }
        }
        #errors
    })
}

static SIGNAL_ARGUMENT: Spec = Spec {
    label: "argument",
    options: &[&[
        set("constraints", "constraints", constraints),
        set("allow_nil?", "allow_nil", boolean),
        some("default", "default", default_value),
        some("description", "description", string),
    ]],
    nested: &[],
};
static SIGNAL: Spec = Spec {
    label: "signal",
    options: &[&[set("phase", "phase", signal_phase), some("description", "description", string)]],
    nested: &[("argument", signal_argument)],
};
static SIGNALS: Spec = Spec {
    label: "signals",
    options: &[&[some("description", "description", string)]],
    nested: &[("signal", signal)],
};
fn signal_argument(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let (argument, _) = argument_with(head, input, &SIGNAL_ARGUMENT, &SIGNAL.names())?;
    Ok(quote! { __e.arguments.push(#argument); })
}
fn signal(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let name = name(input)?;
    let entity = Entity::parse(head, input, &SIGNAL, &SIGNALS.names())?;
    let signal = entity.build(quote! { ::ash::signals::Signal::new(#name) });
    Ok(quote! { __e.signals.push(#signal); })
}
/// `pub BlogSignals { signal :post_created { argument :id, :uuid } }`
pub fn signals(input: ParseStream) -> Result<TokenStream> {
    let (header, name) = parse_header(input, "signals", &[], &mut |_, _| Ok(()))?;
    let mut entity = Entity::default();
    if let Some(docs) = &header.docs {
        entity.push(quote! {
            __e.description =
                ::std::option::Option::Some(::std::string::String::from(#docs));
        });
    }
    let group = parse_braces(input, "pub Name { signal :name { argument :id, :uuid } }")?;
    entity.parse_section(&group, &SIGNALS);
    let definition = entity.build(quote! {
        ::ash::signals::SignalsDef {
            name: ::ash::Atom::new(Self::NAME),
            description: ::std::option::Option::None,
            signals: ::std::vec![],
        }
    });
    let ident = &header.ident;
    let item = header.item();
    let errors = entity::take_errors();
    Ok(quote! {
        #item
        #[allow(dead_code)]
        impl #ident {
            /// The full name of the signals module.
            pub const NAME: &'static str = #name;
            #[doc(hidden)]
            pub fn dsl() -> ::ash::signals::SignalsDef { #definition }
            /// The definition, built on first use.
            pub fn definition() -> &'static ::ash::signals::SignalsDef {
                static DEFINITION: ::std::sync::OnceLock<&'static ::ash::signals::SignalsDef> =
                    ::std::sync::OnceLock::new();
                DEFINITION.get_or_init(|| Self::dsl().build())
            }
            /// A reference to this module, for `ash::signals::emit` and friends.
            pub const fn signals() -> ::ash::signals::SignalsRef {
                ::ash::signals::SignalsRef(Self::definition)
            }
            /// The type of the payload of a signal, for the argument of a listening action:
            /// `argument :signal, BlogSignals::payload("post_created")`.
            pub fn payload(signal: impl ::std::convert::Into<::ash::Atom>) -> ::ash::TypeRef {
                Self::signals().payload(signal)
            }
        }
        impl ::std::convert::From<#ident> for ::ash::signals::SignalsRef {
            fn from(_: #ident) -> ::ash::signals::SignalsRef {
                <#ident>::signals()
            }
        }
        #errors
    })
}

/// `load![author, comments: [author: [name]], shout: { suffix: "?" }, (query)]`
pub fn load(input: ParseStream) -> Result<TokenStream> {
    let mut items = vec![];
    while !input.is_empty() {
        items.push(load_item(input)?);
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(quote! { ::ash::LoadStatement(::std::vec![#(#items),*]) })
}
fn load_item(input: ParseStream) -> Result<TokenStream> {
    let path = quote! { ::ash::load::LoadItem };
    if input.peek(token::Paren) {
        let rust = crate::expr::strip_parens(term::parse_rust(input)?);
        return Ok(quote! { ::ash::__private::to::<#path>(#rust) });
    }
    if input.peek(Token![*]) {
        input.parse::<Token![*]>()?;
        return Ok(quote! { #path::All });
    }
    let name = if input.peek(Token![:]) {
        match input.parse::<Term>()? {
            Term::All(_) => return Ok(quote! { #path::All }),
            Term::Atom(name) => name,
            other => return Err(other.error("expected the name of a field")),
        }
    } else if input.peek(syn::LitStr) {
        let text: syn::LitStr = input.parse()?;
        Name::new(text.value(), text.span())
    } else {
        input.parse()?
    };
    let name = name.atom();
    if !input.peek(Token![:]) {
        return Ok(quote! { #path::from(#name) });
    }
    input.parse::<Token![:]>()?;
    let value = load_value(input)?;
    Ok(quote! { #path::from((#name, #value)) })
}
fn load_value(input: ParseStream) -> Result<TokenStream> {
    if input.peek(token::Bracket) {
        let content;
        syn::bracketed!(content in input);
        return load(&content);
    }
    if input.peek(token::Brace) {
        let content;
        syn::braced!(content in input);
        // `{%{suffix: "?"}, [author: [name]]}`: arguments, and what to load on the result
        if content.peek(Token![%]) {
            let args = content.parse::<Term>()?.map(Scope::Runtime)?;
            content.parse::<Token![,]>()?;
            let nested = load_value(&content)?;
            return Ok(quote! { (#args, #nested) });
        }
        let span = content.span();
        let items = term::parse_items(&content)?;
        if items.is_empty() {
            return Ok(quote! { ::ash::Map::new() });
        }
        return Term::List(items, span).map(Scope::Runtime);
    }
    if input.peek(Token![%]) {
        return input.parse::<Term>()?.map(Scope::Runtime);
    }
    if input.peek(token::Paren) {
        let rust = crate::expr::strip_parens(term::parse_rust(input)?);
        return Ok(quote! { #rust });
    }
    let nested = load_item(input)?;
    Ok(quote! { ::ash::LoadStatement(::std::vec![#nested]) })
}
