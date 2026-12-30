//! The `pub_sub` section.

use crate::convert::*;
use crate::entity::{self, Entity, Head, Opt, Spec, comma, set, some, taken};
use crate::term::{self, Item, Term, path_is_camel};
use crate::util::Name;
use crate::util::at;
use proc_macro2::{Group, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Result, Token};

static PUBLICATION_OPTIONS: &[Opt] = &[
    some("event", "event", event),
    some("returns", "returns", type_ref),
    set("constraints", "constraints", constraints),
    set("previous_values?", "previous_values", boolean),
    some("filter", "filter", function),
    some("transform", "transform", transform),
    set("public?", "public", boolean),
    set("load", "load", load),
    some("dispatcher", "dispatcher", name),
];
static PUBLISH: Spec = Spec { label: "publish", options: &[PUBLICATION_OPTIONS], nested: &[] };
static PUBLISH_ALL: Spec = Spec {
    label: "publish_all",
    options: &[PUBLICATION_OPTIONS, &[set("except", "except", names)]],
    nested: &[],
};
static PUB_SUB: Spec = Spec {
    label: "pub_sub",
    options: &[&[
        taken("module", broker),
        some("prefix", "prefix", string),
        set("delimiter", "delimiter", string),
        some("filter", "filter", function),
        some("transform", "transform", transform),
        set("broadcast_type", "broadcast_type", broadcast_type),
        some("name", "name", name),
    ]],
    nested: &[("publish", publish), ("publish_all", publish)],
};

/// A statement that sets `__e.pub_sub`.
pub fn section(name: &Name, group: &Group) -> TokenStream {
    let mut entity = Entity::default();
    entity.parse_section(group, &PUB_SUB);
    let Some(module) = entity.take("module") else {
        entity::report(Error::new(name.span, "`pub_sub` requires a `module`"));
        return TokenStream::new();
    };
    let section = entity.build(quote! { ::ash::notifier::pub_sub::PubSubDsl::new(#module) });
    quote! { __e.pub_sub = ::std::option::Option::Some(#section); }
}
fn broker(input: ParseStream) -> Result<TokenStream> {
    Ok(module(&term::parse_rust(input)?))
}
/// `String` from an atom or a string.
fn event(input: ParseStream) -> Result<TokenStream> {
    event_term(&input.parse()?)
}
fn event_term(term: &Term) -> Result<TokenStream> {
    let text = match term {
        Term::Atom(name) => name.text.clone(),
        Term::Str(text) => text.value(),
        other => return Err(other.error("expected the name of the event")),
    };
    Ok(quote! { ::std::string::String::from(#text) })
}
/// A function of the notification, or the name of a calculation.
fn transform(input: ParseStream) -> Result<TokenStream> {
    let path = quote! { ::ash::notifier::pub_sub::PublicationTransform };
    if input.peek(Token![:]) {
        let name = name(input)?;
        return Ok(quote! { #path::Calculation(#name) });
    }
    let rust = term::parse_rust(input)?;
    if let syn::Expr::Path(rust) = &rust
        && path_is_camel(&rust.path)
    {
        return Err(Error::new(rust.span(), "expected a function, or the name of a calculation"));
    }
    Ok(quote_spanned! {at(rust.span())=> #path::Function(::std::sync::Arc::new(#rust)) })
}
fn topic(term: &Term) -> Result<TokenStream> {
    let parts = match term {
        Term::List(items, _) => topic_parts(items)?,
        term => vec![topic_part(term)?],
    };
    Ok(quote! { ::std::vec![#(#parts),*] })
}
fn topic_parts(items: &[Item]) -> Result<Vec<TokenStream>> {
    items
        .iter()
        .map(|item| match item {
            Item::Term(term) => topic_part(term),
            Item::Pair(name, _) => {
                Err(Error::new(name.span, "expected a string or the name of a field"))
            }
        })
        .collect()
}
fn topic_part(term: &Term) -> Result<TokenStream> {
    let path = quote! { ::ash::notifier::pub_sub::TopicPart };
    Ok(match term {
        Term::Str(text) => quote! { #path::Text(::std::string::String::from(#text)) },
        Term::Atom(name) => {
            let name = name.atom();
            quote! { #path::Field(#name) }
        }
        Term::Nil(_) => quote! { #path::Nil },
        Term::List(items, _) => {
            let parts = topic_parts(items)?;
            quote! { #path::AnyOf(::std::vec![#(#parts),*]) }
        }
        other => {
            return Err(other.error(
                "expected topic to be a string or a list of strings or attribute names (as atoms)",
            ));
        }
    })
}
/// `publish :action, topic` or `publish_all :type, topic`, with an optional event in front.
fn publish(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let all = head.name.text == "publish_all";
    let usage =
        if all { "publish_all :update, [\"topic\"]" } else { "publish :action, [\"topic\"]" };
    let mut args: Vec<Term> = vec![input.parse()?];
    while entity::has_argument(input) && args.len() < 3 {
        input.parse::<Token![,]>()?;
        args.push(input.parse()?);
    }
    if args.len() < 2 {
        comma(input, usage)?;
    }
    let topic = topic(&args.pop().expect("there are at least two arguments"))?;
    let on = args.pop().expect("there are at least two arguments");
    let spec = if all { &PUBLISH_ALL } else { &PUBLISH };
    let mut entity = Entity::parse(head, input, spec, &PUB_SUB.names())?;
    if let Some(event) = args.pop() {
        let event = event_term(&event)?;
        entity.push(quote! { __e.event = ::std::option::Option::Some(#event); });
    }
    let path = quote! { ::ash::notifier::pub_sub };
    let on = if all {
        let type_ = match &on {
            Term::Atom(name) if name.text == "create" => quote! { Create },
            Term::Atom(name) if name.text == "update" => quote! { Update },
            Term::Atom(name) if name.text == "destroy" => quote! { Destroy },
            other => return Err(other.error("expected `:create`, `:update` or `:destroy`")),
        };
        quote! { #path::PublishOn::Type(::ash::resource::ActionType::#type_) }
    } else {
        let action = on.name()?;
        quote! { #path::PublishOn::Action(#action) }
    };
    let publication = entity.build(quote! { #path::Publication::new(#on, #topic) });
    Ok(quote! { __e.publications.push(#publication); })
}
