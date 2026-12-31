//! The shape shared by everything in a definition: `name arg, arg, option: value { option value }`.

use crate::location;
use crate::util::{self, Name, peek_key};
use proc_macro2::{Group, Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use std::cell::RefCell;
use syn::buffer::Cursor;
use syn::ext::IdentExt;
use syn::parse::{ParseBuffer, ParseStream, Parser};
use syn::{Error, Ident, Result, Token, token};

thread_local! {
    /// The errors found so far. Parsing continues after an error, so that all of them are reported
    /// and the rest of the definition still exists.
    static ERRORS: RefCell<Vec<Error>> = const { RefCell::new(vec![]) };
}
pub fn report(error: Error) {
    ERRORS.with(|errors| errors.borrow_mut().push(error));
}
/// Reports the error of a result.
pub fn ok<T>(result: Result<T>) -> Option<T> {
    result.map_err(report).ok()
}
/// All errors reported since the last call, as items that make compilation fail.
pub fn take_errors() -> TokenStream {
    ERRORS.with(|errors| {
        errors.borrow_mut().drain(..).map(|error| error.to_compile_error()).collect()
    })
}
pub fn error_count() -> usize {
    ERRORS.with(|errors| errors.borrow().len())
}

/// Parses the contents of a group on their own, reporting errors instead of returning them.
pub fn parse_group(group: &Group, parse: impl FnOnce(ParseStream) -> Result<()>) {
    let before = error_count();
    if let Err(error) = parse.parse2(group.stream()) {
        // After a reported error, leftover tokens are no news
        if error_count() == before {
            report(error);
        }
    }
}

/// Where a name in a definition comes from: its doc comment and its span.
pub struct Head<'a> {
    pub name: Name,
    pub docs: Option<String>,
    /// Where the name is, when an entity starts with it.
    pub start: Option<Cursor<'a>>,
}
impl<'a> Head<'a> {
    pub fn new(name: Name) -> Self {
        Head { name, docs: None, start: None }
    }
    /// Where it was written, as an expression: from the name to where `input` is now.
    pub fn location(&self, input: &'a ParseBuffer<'a>) -> Option<TokenStream> {
        Some(location::location(self.start?, input.cursor()))
    }
    /// The statement that tells it to `__e`.
    pub fn locate(&self, input: &'a ParseBuffer<'a>) -> TokenStream {
        let location = self.location(input).into_iter();
        quote! { #(__e.location = #location;)* }
    }
    pub fn span(&self) -> Span {
        self.name.span
    }
}

/// Calls `parse` for each entry in the braces: `name ..` for every one of `names`. Skips over
/// entries with errors.
pub fn parse_block(
    group: &Group,
    what: &str,
    names: &[&str],
    parse: &mut dyn FnMut(&Head, ParseStream) -> Result<()>,
) {
    parse_group(group, |input| {
        parse_entries(input, what, names, parse);
        Ok(())
    });
}
pub fn parse_entries(
    input: ParseStream,
    what: &str,
    names: &[&str],
    parse: &mut dyn FnMut(&Head, ParseStream) -> Result<()>,
) {
    loop {
        while input.peek(Token![,]) || input.peek(Token![;]) {
            let _ = input.parse::<TokenTree>();
        }
        if input.is_empty() {
            return;
        }
        if let Err(error) = parse_entry(input, what, names, parse) {
            report(error);
            recover(input, names);
        }
    }
}
fn parse_entry(
    input: ParseStream,
    what: &str,
    names: &[&str],
    parse: &mut dyn FnMut(&Head, ParseStream) -> Result<()>,
) -> Result<()> {
    let docs = parse_docs(input)?;
    if input.is_empty() {
        return Err(input.error("expected something after this comment"));
    }
    if !input.peek(Ident::peek_any) {
        let list: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
        return Err(input.error(format!("expected one of: {}", list.join(", "))));
    }
    let start = Some(input.cursor());
    let name: Name = input.parse()?;
    if !names.contains(&name.text.as_str()) {
        return Err(util::unknown(what, &name, names));
    }
    parse(&Head { name, docs, start }, input)
}
/// Skips to something that looks like the start of the next entry.
fn recover(input: ParseStream, names: &[&str]) {
    let mut after_colon = false;
    while !input.is_empty() {
        let ahead = input.fork();
        if !after_colon
            && ahead.parse::<Name>().is_ok_and(|name| names.contains(&name.text.as_str()))
        {
            return;
        }
        after_colon = input.peek(Token![:]);
        let _ = input.parse::<TokenTree>();
    }
}

/// Parses doc comments.
pub fn parse_docs(input: ParseStream) -> Result<Option<String>> {
    let mut lines = vec![];
    for attribute in input.call(syn::Attribute::parse_outer)? {
        match &attribute.meta {
            syn::Meta::NameValue(syn::MetaNameValue {
                path,
                value: syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(text), .. }),
                ..
            }) if path.is_ident("doc") => {
                let text = text.value();
                lines.push(text.strip_prefix(' ').unwrap_or(&text).to_owned());
            }
            _ => {
                return Err(Error::new_spanned(attribute, "only doc comments are allowed here"));
            }
        }
    }
    Ok((!lines.is_empty()).then(|| lines.join("\n")))
}

/// Parses the options of an entity: first inline, as `, name: value`, and then in braces, as
/// `name value`. `siblings` are the names that can follow the entity. `bare` entities have no
/// arguments, so there is no comma in front of the first option.
pub fn parse_options(
    input: ParseStream,
    what: &str,
    names: &[&str],
    siblings: &[&str],
    mut bare: bool,
    parse: &mut dyn FnMut(&Head, ParseStream) -> Result<()>,
) -> Result<()> {
    let mut block_names = names.to_vec();
    block_names.sort();
    loop {
        let ahead = input.fork();
        if ahead.peek(Token![,]) {
            ahead.parse::<Token![,]>()?;
        } else if !bare {
            break;
        }
        if !peek_key(&ahead) {
            break;
        }
        let known = |name: &Name| names.contains(&name.text.as_str());
        let name: Name = ahead.parse()?;
        // `, attribute :next` is a separator, and the next entity
        if !known(&name) && siblings.contains(&name.text.as_str()) {
            break;
        }
        input.parse::<Option<Token![,]>>()?;
        let start = Some(input.cursor());
        let name: Name = input.parse()?;
        if !known(&name) {
            return Err(util::unknown(&format!("option of {what}"), &name, &block_names));
        }
        input.parse::<Token![:]>()?;
        parse(&Head { name, docs: None, start }, input)?;
        bare = false;
    }
    if input.peek(token::Brace) {
        let group: Group = input.parse()?;
        let mut parse = |head: &Head, input: ParseStream| {
            // `name: value` is fine as well, but `name :atom` is not a colon
            if input.peek(Token![:]) && !input.peek(Token![::]) {
                let ahead = input.fork();
                ahead.parse::<Token![:]>()?;
                if !ahead.peek(Ident::peek_any)
                    && !ahead.peek(syn::LitStr)
                    && !ahead.peek(Token![*])
                {
                    input.parse::<Token![:]>()?;
                }
            }
            parse(head, input)
        };
        parse_block(&group, &format!("option of {what}"), &block_names, &mut parse);
    }
    Ok(())
}

/// The options that were given so far, to refuse those that are given twice.
#[derive(Default)]
pub struct Given(Vec<String>);
impl Given {
    pub fn add(&mut self, name: &Name) -> Result<()> {
        if self.0.contains(&name.text) {
            return Err(Error::new(name.span, format!("`{}` is given more than once", name.text)));
        }
        self.0.push(name.text.clone());
        Ok(())
    }
}

/// Turns the tokens of a value into a Rust expression of the right type.
pub type Convert = fn(ParseStream) -> Result<TokenStream>;

/// An option that sets a field.
#[derive(Clone, Copy)]
pub struct Opt {
    pub name: &'static str,
    field: &'static str,
    convert: Convert,
    wrap: Wrap,
}
#[derive(Clone, Copy)]
enum Wrap {
    Plain,
    Some,
    /// Also sets a field to where the option was written.
    Located(&'static str),
    /// Any other statement with the value.
    With(fn(&TokenStream) -> TokenStream),
    /// Left to the code that handles the entity, see [`Entity::take`].
    Taken,
}
/// `field = value`
pub const fn set(name: &'static str, field: &'static str, convert: Convert) -> Opt {
    Opt { name, field, convert, wrap: Wrap::Plain }
}
/// `field = Some(value)`
pub const fn some(name: &'static str, field: &'static str, convert: Convert) -> Opt {
    Opt { name, field, convert, wrap: Wrap::Some }
}
/// `field = Some(value)`, and another field for its location.
pub const fn located(
    name: &'static str,
    field: &'static str,
    location: &'static str,
    convert: Convert,
) -> Opt {
    Opt { name, field, convert, wrap: Wrap::Located(location) }
}
/// The statement that `statement` makes from the value.
pub const fn with(
    name: &'static str,
    convert: Convert,
    statement: fn(&TokenStream) -> TokenStream,
) -> Opt {
    Opt { name, field: "", convert, wrap: Wrap::With(statement) }
}
pub const fn taken(name: &'static str, convert: Convert) -> Opt {
    Opt { name, field: "", convert, wrap: Wrap::Taken }
}

/// A nested entity: its name, and a function that returns a statement which adds it to `__e`.
pub type Nested = (&'static str, fn(&Head, ParseStream) -> Result<TokenStream>);

/// What an entity accepts.
pub struct Spec {
    /// The name in error messages.
    pub label: &'static str,
    pub options: &'static [&'static [Opt]],
    pub nested: &'static [Nested],
}
impl Spec {
    fn option(&self, name: &str) -> Option<&'static Opt> {
        self.options.iter().flat_map(|group| group.iter()).find(|option| option.name == name)
    }
    pub fn names(&self) -> Vec<&'static str> {
        let options = self.options.iter().flat_map(|group| group.iter()).map(|option| option.name);
        options.chain(self.nested.iter().map(|(name, _)| *name)).collect()
    }
}

/// A parsed entity: the options in the order they were written.
#[derive(Default)]
pub struct Entity {
    values: Vec<(&'static Opt, Span, TokenStream)>,
    statements: Vec<TokenStream>,
}
impl Entity {
    /// Parses the options after the arguments.
    pub fn parse(head: &Head, input: ParseStream, spec: &Spec, siblings: &[&str]) -> Result<Self> {
        Entity::parse_with(head, input, spec, siblings, false)
    }
    /// [`Entity::parse`] for entities without arguments.
    pub fn parse_bare(head: &Head, input: ParseStream, spec: &Spec) -> Result<Self> {
        Entity::parse_with(head, input, spec, &[], true)
    }
    fn parse_with(
        head: &Head,
        input: ParseStream,
        spec: &Spec,
        siblings: &[&str],
        bare: bool,
    ) -> Result<Self> {
        let mut entity = Entity::default();
        if let (Some(docs), Some(option)) = (&head.docs, spec.option("description")) {
            let docs = quote! { ::std::string::String::from(#docs) };
            entity.push(match option.wrap {
                Wrap::With(statement) => statement(&docs),
                _ => quote! { __e.description = ::std::option::Option::Some(#docs); },
            });
        }
        parse_options(input, spec.label, &spec.names(), siblings, bare, &mut |head, input| {
            entity.entry(head, input, spec)
        })?;
        Ok(entity)
    }
    /// Parses the contents of a section.
    pub fn parse_section(&mut self, group: &Group, spec: &Spec) {
        let what = format!("entry of `{}`", spec.label);
        parse_block(group, &what, &spec.names(), &mut |head, input| self.entry(head, input, spec));
    }
    /// Parses entries up to the end of the input.
    pub fn parse_entries(&mut self, input: ParseStream, spec: &Spec) {
        let what = format!("entry of `{}`", spec.label);
        parse_entries(input, &what, &spec.names(), &mut |head, input| {
            self.entry(head, input, spec)
        });
    }
    fn entry(&mut self, head: &Head, input: ParseStream, spec: &Spec) -> Result<()> {
        let name = &head.name;
        let Some(option) = spec.option(&name.text) else {
            let (_, nested) = spec
                .nested
                .iter()
                .find(|(nested, _)| *nested == name.text)
                .expect("the name was checked");
            let statement = nested(head, input)?;
            self.push(statement);
            return Ok(());
        };
        if self.values.iter().any(|(given, _, _)| given.name == option.name) {
            return Err(Error::new(name.span, format!("`{}` is given more than once", name.text)));
        }
        if input.is_empty() {
            return Err(Error::new(name.span, format!("expected a value for `{}`", name.text)));
        }
        let value = (option.convert)(input)?;
        self.values.push((option, name.span, value.clone()));
        let value = match option.wrap {
            Wrap::Plain => value,
            Wrap::Some => quote! { ::std::option::Option::Some(#value) },
            Wrap::Located(field) => {
                let field = Ident::new(field, name.span);
                if let Some(location) = head.location(input) {
                    self.push(quote! { __e.#field = #location; });
                }
                quote! { ::std::option::Option::Some(#value) }
            }
            Wrap::With(statement) => {
                self.push(statement(&value));
                return Ok(());
            }
            Wrap::Taken => return Ok(()),
        };
        let field = Ident::new(option.field, name.span);
        self.push(quote! { __e.#field = #value; });
        Ok(())
    }
    pub fn push(&mut self, statement: TokenStream) {
        self.statements.push(statement);
    }
    /// The value of an option declared with [`taken`].
    pub fn take(&self, name: &str) -> Option<&TokenStream> {
        self.values.iter().find(|(option, _, _)| option.name == name).map(|(_, _, value)| value)
    }
    pub fn has(&self, name: &str) -> bool {
        self.take(name).is_some()
    }
    /// An expression that makes the entity: `constructor`, changed by the options.
    pub fn build(&self, constructor: impl ToTokens) -> TokenStream {
        let statements = &self.statements;
        quote! {{
            #[allow(unused_mut)]
            let mut __e = #constructor;
            #(#statements)*
            __e
        }}
    }
    pub fn statements(&self) -> &[TokenStream] {
        &self.statements
    }
}

/// Parses the comma after an argument.
pub fn comma(input: ParseStream, usage: &str) -> Result<()> {
    if !input.peek(Token![,]) {
        return Err(input.error(format!("expected `, ..`, as in `{usage}`")));
    }
    input.parse::<Token![,]>()?;
    Ok(())
}
/// Whether another argument follows, and not an option.
pub fn has_argument(input: ParseStream) -> bool {
    let ahead = input.fork();
    ahead.parse::<Token![,]>().is_ok() && !ahead.is_empty() && !peek_key(&ahead)
}
