//! Sections that Ash knows nothing about: the options of data layers and extensions.

use crate::entity::{parse_docs, parse_group, report};
use crate::term::{Item, Scope, Term};
use crate::util::{Name, peek_key};
use proc_macro2::{Group, TokenStream, TokenTree};
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::ParseStream;
use syn::{Result, Token, token};

/// A `DslSection` expression. Entries are read by their shape: `name value` is an option,
/// `name { .. }` a nested section, and anything with several arguments or options an entity. A name
/// that is used several times belongs to entities, too.
pub fn section(group: &Group) -> TokenStream {
    let mut sections = vec![];
    let mut entries = vec![];
    parse_group(group, |input| {
        while !input.is_empty() {
            if input.peek(Token![,]) || input.peek(Token![;]) {
                input.parse::<TokenTree>()?;
                continue;
            }
            match entry(input, &mut sections) {
                Ok(entry) => entries.extend(entry),
                Err(error) => {
                    report(error);
                    input.parse::<TokenStream>()?;
                }
            }
        }
        Ok(())
    });
    let (options, entities) = options_and_entities(entries);
    quote! {
        ::ash::resource::DslSection {
            options: ::ash::Keyword(::std::vec![#(#options),*]),
            entities: ::std::vec![#(#entities),*],
            sections: ::std::iter::FromIterator::from_iter(
                ::std::vec::Vec::<(::ash::Atom, ::ash::resource::DslSection)>::from([
                    #(#sections),*
                ])
            ),
        }
    }
}
/// Parses an option or entity, or adds a section to `sections`.
fn entry(input: ParseStream, sections: &mut Vec<TokenStream>) -> Result<Option<Entity>> {
    let name = entry_name(input)?;
    if input.peek(token::Brace) {
        let (name, section) = (name.atom(), section(&input.parse()?));
        sections.push(quote! { (#name, #section) });
        return Ok(None);
    }
    Entity::parse(&name, input).map(Some)
}
fn entry_name(input: ParseStream) -> Result<Name> {
    parse_docs(input)?;
    let name: Name = input.parse()?;
    if input.peek(Token![:]) && !input.peek(Token![::]) && !input.peek2(syn::Ident::peek_any) {
        input.parse::<Token![:]>()?;
    }
    Ok(name)
}
/// Splits entries by their shape.
fn options_and_entities(entries: Vec<Entity>) -> (Vec<TokenStream>, Vec<TokenStream>) {
    let is_repeated =
        |entry: &Entity| entries.iter().filter(|other| other.text == entry.text).count() > 1;
    let is_option = |entry: &&Entity| entry.is_single_value() && !is_repeated(entry);
    let options = entries.iter().filter(is_option).map(|entry| {
        let (name, value) = (&entry.name, &entry.args[0]);
        quote! { (#name, #value) }
    });
    let entities = entries.iter().filter(|entry| !is_option(entry)).map(Entity::tokens);
    (options.collect(), entities.collect())
}

struct Entity {
    text: String,
    name: TokenStream,
    args: Vec<TokenStream>,
    options: Vec<TokenStream>,
    entities: Vec<TokenStream>,
}
impl Entity {
    fn parse(name: &Name, input: ParseStream) -> Result<Self> {
        let mut entity = Entity {
            text: name.text.clone(),
            name: name.atom(),
            args: vec![],
            options: vec![],
            entities: vec![],
        };
        let mut more = !input.is_empty();
        while more {
            if peek_key(input) {
                let Item::Pair(name, value) = input.parse()? else { unreachable!("it is a pair") };
                entity.option(&name, &value);
            } else {
                entity.args.push(input.parse::<Term>()?.value_in(Scope::Definition));
            }
            more = input.peek(Token![,]);
            if more {
                input.parse::<Token![,]>()?;
                more = !input.is_empty();
            }
        }
        if input.peek(token::Brace) {
            let group: Group = input.parse()?;
            parse_group(&group, |input| entity.block(input));
        }
        Ok(entity)
    }
    fn option(&mut self, name: &Name, value: &Term) {
        let (name, value) = (name.atom(), value.value_in(Scope::Definition));
        self.options.push(quote! { (#name, #value) });
    }
    /// `name value` is an option, everything else a nested entity.
    fn block(&mut self, input: ParseStream) -> Result<()> {
        let mut entries = vec![];
        while !input.is_empty() {
            if input.peek(Token![,]) || input.peek(Token![;]) {
                input.parse::<TokenTree>()?;
                continue;
            }
            let name = entry_name(input)?;
            entries.push(Entity::parse(&name, input)?);
        }
        let (options, entities) = options_and_entities(entries);
        self.options.extend(options);
        self.entities.extend(entities);
        Ok(())
    }
    fn is_single_value(&self) -> bool {
        self.args.len() == 1 && self.options.is_empty() && self.entities.is_empty()
    }
    fn tokens(&self) -> TokenStream {
        let Entity { name, args, options, entities, .. } = self;
        quote! {
            ::ash::resource::DslEntity {
                name: #name,
                args: ::std::vec![#(#args),*],
                options: ::ash::Keyword(::std::vec![#(#options),*]),
                entities: ::std::vec![#(#entities),*],
            }
        }
    }
}
