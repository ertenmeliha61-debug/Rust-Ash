//! Elixir style literals: `:atom`, `[key: 1]`, `%{key: 1}`, `{:a, :b}` and so on.

use crate::expr;
use crate::util::at;
use crate::util::{Name, domain_ref, is_camel, peek_call, peek_key, peek_word, resource_ref};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::parse::discouraged::Speculative;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Error, Ident, Lit, Result, Token, braced, bracketed, parenthesized, token};

pub enum Term {
    Nil(Span),
    Bool(bool, Span),
    /// A number, with its `Value` expression.
    Number(syn::Expr, TokenStream),
    Str(syn::LitStr),
    Atom(Name),
    /// `:*`
    All(Span),
    List(Vec<Item>, Span),
    Tuple(Vec<Term>, Span),
    Map(Vec<(Term, Term)>, Span),
    /// Any other literal, as an expression of type `Value`.
    Value(TokenStream, Span),
    /// `expr(..)` or a template, as an expression of type `Expr`.
    Expr(TokenStream, Span),
    Rust(syn::Expr),
}
pub enum Item {
    Term(Term),
    Pair(Name, Term),
}

impl Parse for Term {
    fn parse(input: ParseStream) -> Result<Self> {
        if input.is_empty() {
            return Err(input.error("expected a value"));
        }
        if input.peek(Token![:]) && !input.peek(Token![::]) {
            return parse_atom(input);
        }
        let span = input.span();
        if input.peek(Token![~]) {
            return Ok(Term::Value(parse_sigil(input)?, span));
        }
        if peek_word(input, "nil") && !input.peek2(Token![::]) {
            input.parse::<Ident>()?;
            return Ok(Term::Nil(span));
        }
        if let Some(literal) = parse_literal(input)? {
            return Ok(literal);
        }
        if input.peek(token::Bracket) {
            let content;
            bracketed!(content in input);
            return Ok(Term::List(parse_items(&content)?, span));
        }
        if input.peek(token::Brace) {
            let content;
            braced!(content in input);
            let items = content.parse_terminated(Term::parse, Token![,])?;
            return Ok(Term::Tuple(items.into_iter().collect(), span));
        }
        if input.peek(Token![%]) {
            input.parse::<Token![%]>()?;
            if !input.peek(token::Brace) {
                return Err(input.error("expected `{`: maps are written as `%{key: value}`"));
            }
            let content;
            braced!(content in input);
            return Ok(Term::Map(parse_map(&content)?, span));
        }
        if peek_call(input, "expr") {
            input.parse::<Ident>()?;
            let content;
            parenthesized!(content in input);
            return Ok(Term::Expr(expr::expand(&content)?, span));
        }
        if input.peek(Token![^]) {
            input.parse::<Token![^]>()?;
            return match expr::parse_template(input)? {
                Some(template) => Ok(Term::Expr(template, span)),
                None => parse_rust(input).map(Term::Rust),
            };
        }
        if let Some(template) = expr::parse_template(input)? {
            return Ok(Term::Expr(template, span));
        }
        parse_rust(input).map(Term::Rust)
    }
}

/// A Rust expression. Stops in front of `{`, which starts the options of an entity.
pub fn parse_rust(input: ParseStream) -> Result<syn::Expr> {
    syn::Expr::parse_without_eager_brace(input)
}

/// The implementation of a behaviour: a Rust expression, or a struct with its fields, written as
/// `{MyChange, field: value}`.
pub fn parse_implementation(input: ParseStream) -> Result<syn::Expr> {
    if !input.peek(token::Brace) {
        return parse_rust(input);
    }
    let content;
    braced!(content in input);
    let path: syn::Path = content
        .parse()
        .map_err(|error| Error::new(error.span(), "expected `{MyStruct, field: value}`"))?;
    let mut fields = vec![];
    let mut rest = None;
    let mut parse_fields = |content: ParseStream| {
        while !content.is_empty() {
            if content.peek(Token![..]) {
                rest = Some(content.parse::<TokenStream>()?);
                break;
            }
            let name: Ident = content.call(Ident::parse_any)?;
            content.parse::<Token![:]>()?;
            let value = parse_field(content)?;
            fields.push(quote! { #name: #value });
            if !content.is_empty() {
                content.parse::<Token![,]>()?;
            }
        }
        Ok::<_, Error>(())
    };
    if !content.is_empty() {
        content.parse::<Token![,]>()?;
    }
    if content.peek(token::Bracket) {
        // `{MyChange, [field: value]}`
        let list;
        bracketed!(list in content);
        parse_fields(&list)?;
    } else {
        parse_fields(&content)?;
    }
    if fields.is_empty() && rest.is_none() {
        return Ok(syn::parse_quote! { #path });
    }
    Ok(syn::parse_quote! { #path { #(#fields,)* #rest } })
}
/// The value of a field. Names, texts and expressions are converted to its type, anything else is
/// Rust.
fn parse_field(input: ParseStream) -> Result<TokenStream> {
    let span = input.span();
    let ahead = input.fork();
    let value = match ahead.parse::<Term>() {
        Ok(Term::Atom(name)) => name.atom(),
        Ok(Term::Str(text)) => text.to_token_stream(),
        Ok(Term::Expr(expr, _)) => expr,
        Ok(term @ Term::Map(..)) => term.map(Scope::Definition)?,
        Ok(term @ Term::List(..)) if term.keyword(Scope::Definition).is_ok() => match &term {
            Term::List(items, _) if items.is_empty() => quote! { [] },
            term => term.keyword(Scope::Definition)?,
        },
        Ok(Term::List(items, _))
            if items.iter().all(|item| matches!(item, Item::Term(Term::Atom(_)))) =>
        {
            let names = items.iter().filter_map(|item| match item {
                Item::Term(Term::Atom(name)) => Some(name.atom()),
                _ => None,
            });
            quote! { [#(#names),*] }
        }
        _ => return Ok(input.parse::<syn::Expr>()?.to_token_stream()),
    };
    if !ahead.is_empty() && !ahead.peek(Token![,]) {
        return Ok(input.parse::<syn::Expr>()?.to_token_stream());
    }
    input.advance_to(&ahead);
    Ok(quote_spanned! {at(span)=> ::std::convert::Into::into(#value) })
}

fn parse_literal(input: ParseStream) -> Result<Option<Term>> {
    let ahead = input.fork();
    let minus = ahead.parse::<Option<Token![-]>>()?;
    let Ok(literal) = ahead.parse::<Lit>() else { return Ok(None) };
    // `"text".to_string()` and `60 * SECOND` are Rust expressions
    let continues = ahead.peek(Token![.])
        || ahead.peek(Token![as])
        || ahead.peek(Token![*])
        || ahead.peek(Token![/])
        || ahead.peek(Token![+])
        || ahead.peek(Token![-]);
    if continues {
        return Ok(None);
    }
    Ok(match literal {
        Lit::Str(literal) if minus.is_none() => {
            input.parse::<Lit>()?;
            Some(Term::Str(literal))
        }
        Lit::Bool(literal) if minus.is_none() => {
            input.parse::<Lit>()?;
            Some(Term::Bool(literal.value, literal.span))
        }
        Lit::Int(_) | Lit::Float(_) => {
            input.parse::<Option<Token![-]>>()?;
            input.parse::<Lit>()?;
            let value = expr::number(&literal, minus)?;
            Some(Term::Number(syn::parse2(quote! { #minus #literal })?, value))
        }
        _ => None,
    })
}

/// Parses `:name`, `:"any text"` or `:*`. `:true`, `:false` and `:nil` are the literals.
pub fn parse_atom(input: ParseStream) -> Result<Term> {
    let colon: Token![:] = input.parse()?;
    if input.peek(Token![*]) {
        input.parse::<Token![*]>()?;
        return Ok(Term::All(colon.span));
    }
    if input.peek(syn::LitStr) {
        let text: syn::LitStr = input.parse()?;
        return Ok(Term::Atom(Name { quoted: true, ..Name::new(text.value(), text.span()) }));
    }
    if !input.peek(Ident::peek_any) {
        return Err(input.error("expected a name after `:`"));
    }
    let name: Name = input.parse()?;
    Ok(match name.text.as_str() {
        "true" => Term::Bool(true, name.span),
        "false" => Term::Bool(false, name.span),
        "nil" => Term::Nil(name.span),
        _ => Term::Atom(name),
    })
}

/// Parses `~D[2020-01-01]`, `~T[10:00:00]`, `~N[..]`, `~U[..]`, `~i(..)` and `~w(..)`, into a
/// `Value` expression.
pub fn parse_sigil(input: ParseStream) -> Result<TokenStream> {
    input.parse::<Token![~]>()?;
    let sigil: Ident = input.call(Ident::parse_any)?;
    let span = sigil.span();
    let TokenTree::Group(group) = input.parse::<TokenTree>()? else {
        return Err(Error::new(span, "expected `~D[..]`, `~T[..]`, `~N[..]` or `~U[..]`"));
    };
    let private = quote! { ::ash::__private };
    let compact: String = group.stream().into_iter().map(|t| flat_text(&t)).collect();
    let datetime = || match compact.split_at_checked(10) {
        Some((date, time)) if !time.starts_with('T') => format!("{date}T{time}"),
        _ => compact.clone(),
    };
    Ok(match sigil.to_string().as_str() {
        "D" => quote_spanned! {at(span)=> #private::date(#compact) },
        "T" => quote_spanned! {at(span)=> #private::time(#compact) },
        "N" => {
            let text = datetime();
            quote_spanned! {at(span)=> #private::naive_datetime(#text) }
        }
        "U" => {
            let text = datetime();
            quote_spanned! {at(span)=> #private::datetime(#text) }
        }
        "w" => {
            let atoms = peek_word(input, "a");
            if atoms {
                input.parse::<Ident>()?;
            }
            let words = group.stream().into_iter().map(|token| {
                let text = flat_text(&token);
                if atoms {
                    quote! { ::ash::Value::Atom(::ash::Atom::new(#text)) }
                } else {
                    quote! { ::ash::Value::str(#text) }
                }
            });
            quote_spanned! {at(span)=> #private::list(::std::vec![#(#words),*]) }
        }
        "r" => {
            return Err(Error::new(span, "regular expressions are written as strings: `r\"..\"`"));
        }
        "i" => {
            return Err(Error::new(span, "case insensitive strings are written as `ci(\"..\")`"));
        }
        _ => return Err(Error::new(span, "unknown sigil, expected `D`, `T`, `N`, `U` or `w`")),
    })
}
fn flat_text(token: &TokenTree) -> String {
    match token {
        TokenTree::Group(group) => group.stream().into_iter().map(|t| flat_text(&t)).collect(),
        TokenTree::Literal(literal) => match syn::parse2::<Lit>(literal.to_token_stream()) {
            Ok(Lit::Str(text)) => text.value(),
            _ => literal.to_string(),
        },
        token => token.to_string(),
    }
}

/// The items of a list: terms, and `key: value` pairs.
pub fn parse_items(input: ParseStream) -> Result<Vec<Item>> {
    let mut items = vec![];
    while !input.is_empty() {
        items.push(input.parse()?);
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(items)
}
impl Parse for Item {
    fn parse(input: ParseStream) -> Result<Self> {
        if peek_key(input) {
            let name: Name = input.parse()?;
            input.parse::<Token![:]>()?;
            Ok(Item::Pair(name, input.parse()?))
        } else if input.peek(syn::LitStr) && input.peek2(Token![:]) {
            let name: syn::LitStr = input.parse()?;
            input.parse::<Token![:]>()?;
            Ok(Item::Pair(Name::new(name.value(), name.span()), input.parse()?))
        } else {
            input.parse().map(Item::Term)
        }
    }
}
fn parse_map(input: ParseStream) -> Result<Vec<(Term, Term)>> {
    let mut items = vec![];
    while !input.is_empty() {
        let key = if peek_key(input) { Term::Atom(input.parse()?) } else { input.parse()? };
        if input.peek(Token![:]) {
            input.parse::<Token![:]>()?;
        } else {
            input.parse::<Token![=>]>()?;
        }
        items.push((key, input.parse()?));
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(items)
}

/// How plain Rust paths are read in values.
#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    /// In a function body: names are variables.
    Runtime,
    /// In a definition: names are functions, constants, types and so on.
    Definition,
}

impl Term {
    pub fn span(&self) -> Span {
        match self {
            Term::Nil(span)
            | Term::Bool(_, span)
            | Term::All(span)
            | Term::List(_, span)
            | Term::Tuple(_, span)
            | Term::Map(_, span)
            | Term::Value(_, span)
            | Term::Expr(_, span) => *span,
            Term::Number(expr, _) => expr.span(),
            Term::Str(text) => text.span(),
            Term::Atom(name) => name.span,
            Term::Rust(expr) => expr.span(),
        }
    }
    pub fn error(&self, message: impl std::fmt::Display) -> Error {
        Error::new(self.span(), message)
    }
    pub fn is_atom(&self, text: &str) -> bool {
        matches!(self, Term::Atom(name) if name.text == text)
    }

    /// An expression of type `Value`.
    pub fn value(&self) -> TokenStream {
        self.value_in(Scope::Runtime)
    }
    pub fn value_in(&self, scope: Scope) -> TokenStream {
        match self {
            Term::Nil(_) => quote! { ::ash::Value::Nil },
            Term::Bool(value, _) => quote! { ::ash::Value::Bool(#value) },
            Term::Number(_, value) | Term::Value(value, _) => value.clone(),
            Term::Str(text) => quote_spanned! {at(text.span())=> ::ash::Value::str(#text) },
            Term::Atom(name) => {
                let atom = name.atom();
                quote! { ::ash::Value::Atom(#atom) }
            }
            Term::All(_) => quote! { ::ash::Value::Atom(::ash::Atom::new("*")) },
            Term::List(items, _) if is_keyword(items) => {
                let pairs = pairs(items).map(|(name, term)| {
                    let (text, value) = (&name.text, term.value_for_key(&name.text, scope));
                    quote! { (#text, #value) }
                });
                quote! { ::ash::__private::keyword(::std::vec![#(#pairs),*]) }
            }
            Term::List(items, _) => {
                let items = items.iter().map(|item| match item {
                    Item::Term(term) => term.value_in(scope),
                    Item::Pair(name, term) => {
                        let (name, value) = (name.atom(), term.value_for_key(&name.text, scope));
                        quote! {
                            ::ash::__private::tuple(::std::vec![::ash::Value::Atom(#name), #value])
                        }
                    }
                });
                quote! { ::ash::__private::list(::std::vec![#(#items),*]) }
            }
            Term::Tuple(items, _) => {
                let items = items.iter().map(|item| item.value_in(scope));
                quote! { ::ash::__private::tuple(::std::vec![#(#items),*]) }
            }
            Term::Map(items, _) => {
                let items = items.iter().map(|(key, value)| {
                    let value = match key {
                        Term::Atom(name) => value.value_for_key(&name.text, scope),
                        _ => value.value_in(scope),
                    };
                    let key = key.value_in(scope);
                    quote! { (#key, #value) }
                });
                quote! { ::ash::__private::map(::std::vec![#(#items),*]) }
            }
            Term::Expr(expr, _) => quote! { ::ash::Value::expr(#expr) },
            Term::Rust(rust) => rust_value(rust, scope),
        }
    }
    /// The value of an option, where some names give a path a meaning: `type: Status`,
    /// `instance_of: Post` and `eager_validate_with: Blog`.
    fn value_for_key(&self, key: &str, scope: Scope) -> TokenStream {
        match (self, key) {
            (
                Term::Rust(syn::Expr::Path(path)),
                "type" | "inner_type" | "subtype_of" | "returns",
            ) if path_is_camel(&path.path) => {
                quote_spanned! {at(path.span())=>
                    ::ash::Value::Type(<#path as ::ash::types::AsType>::type_ref())
                }
            }
            (Term::Tuple(items, _), "type" | "inner_type" | "subtype_of" | "returns")
                if items.len() == 2 && items[0].is_atom("array") =>
            {
                let inner = items[1].value_for_key(key, scope);
                quote! {
                    ::ash::__private::array_type(#inner)
                }
            }
            (Term::Rust(syn::Expr::Path(path)), "instance_of" | "resource")
                if path_is_camel(&path.path) =>
            {
                let resource = resource_ref(path);
                quote! { ::ash::__private::resource_value(#resource) }
            }
            (Term::Rust(syn::Expr::Path(path)), "eager_validate_with" | "domain")
                if path_is_camel(&path.path) =>
            {
                let domain = domain_ref(path);
                quote! { ::ash::__private::domain_value(#domain) }
            }
            _ => self.value_in(scope),
        }
    }
    /// An expression of type `Expr`.
    pub fn expr(&self) -> TokenStream {
        self.expr_in(Scope::Runtime)
    }
    pub fn expr_in(&self, scope: Scope) -> TokenStream {
        match self {
            Term::Expr(expr, _) => expr.clone(),
            Term::Rust(rust) if function(rust).is_none() || scope == Scope::Runtime => {
                expr::from_rust(rust)
            }
            _ => {
                let value = self.value_in(scope);
                quote_spanned! {at(self.span())=> ::ash::Expr::value(#value) }
            }
        }
    }
    /// An expression of type `Atom`.
    pub fn name(&self) -> Result<TokenStream> {
        Ok(match self {
            Term::Atom(name) => name.atom(),
            Term::Str(text) => quote! { ::ash::Atom::new(#text) },
            Term::Rust(rust) => {
                quote_spanned! {at(rust.span())=> ::ash::__private::to::<::ash::Atom>(#rust) }
            }
            Term::All(_) => quote! { ::ash::Atom::new("*") },
            _ => return Err(self.error("expected a name such as `:name`")),
        })
    }
    /// A `Vec<Atom>` expression from a name or a list of names. Rust expressions, such as constants,
    /// can stand for several names, also inside of a list.
    pub fn names(&self) -> Result<TokenStream> {
        match self {
            Term::List(items, _) => {
                let mut spread = false;
                let names = items
                    .iter()
                    .map(|item| match item {
                        Item::Term(term) => {
                            spread |= matches!(term, Term::Rust(_));
                            Ok(term)
                        }
                        Item::Pair(name, _) => {
                            Err(Error::new(name.span, "expected a name such as `:name`"))
                        }
                    })
                    .collect::<Result<Vec<_>>>()?;
                if spread {
                    let names = names.into_iter().map(Term::names).collect::<Result<Vec<_>>>()?;
                    return Ok(quote! { [#(#names),*].concat() });
                }
                let names = names.into_iter().map(Term::name).collect::<Result<Vec<_>>>()?;
                Ok(quote! { ::std::vec![#(#names),*] })
            }
            Term::Rust(rust) => {
                let rust = expr::strip_parens(rust.clone());
                Ok(quote_spanned! {at(rust.span())=> ::ash::__private::names(#rust) })
            }
            term => {
                let name = term.name()?;
                Ok(quote! { ::std::vec![#name] })
            }
        }
    }
    /// A `Map` expression from a map or keyword list.
    pub fn map(&self, scope: Scope) -> Result<TokenStream> {
        match self {
            Term::List(items, _) if !items.is_empty() && !is_keyword(items) => {
                Err(self.error("expected a map such as `%{key: 1}`"))
            }
            Term::Map(..) | Term::List(..) => {
                let value = self.value_in(scope);
                Ok(quote_spanned! {at(self.span())=> ::ash::__private::into_map(#value) })
            }
            Term::Rust(rust) => {
                Ok(quote_spanned! {at(rust.span())=> ::ash::__private::to::<::ash::Map>(#rust) })
            }
            _ => Err(self.error("expected a map such as `%{key: 1}`")),
        }
    }
    /// A `Keyword` expression from a keyword list.
    pub fn keyword(&self, scope: Scope) -> Result<TokenStream> {
        match self {
            Term::List(items, _) if items.is_empty() => Ok(quote! { ::ash::Keyword::new() }),
            Term::List(items, _) if is_keyword(items) => {
                let value = self.value_in(scope);
                Ok(quote_spanned! {at(self.span())=> ::ash::__private::into_keyword(#value) })
            }
            Term::Rust(rust) => Ok(
                quote_spanned! {at(rust.span())=> ::ash::__private::to::<::ash::Keyword>(#rust) },
            ),
            _ => Err(self.error("expected a keyword list such as `[key: 1]`")),
        }
    }
}

pub fn is_keyword(items: &[Item]) -> bool {
    !items.is_empty() && items.iter().all(|item| matches!(item, Item::Pair(..)))
}
pub fn pairs(items: &[Item]) -> impl Iterator<Item = (&Name, &Term)> {
    items.iter().filter_map(|item| match item {
        Item::Pair(name, term) => Some((name, term)),
        Item::Term(_) => None,
    })
}
pub fn path_is_camel(path: &syn::Path) -> bool {
    path.segments.last().is_some_and(|segment| is_camel(&segment.ident.to_string()))
}

/// A function given in a definition: a closure, or the path of a function. Returns its number of
/// arguments when it is known, and a name for it.
pub fn function(rust: &syn::Expr) -> Option<(Option<usize>, TokenStream)> {
    match rust {
        syn::Expr::Closure(closure) => {
            let label = quote_spanned! {at(closure.span())=>
                ::std::concat!(::std::module_path!(), ":", ::std::line!(), ":", ::std::column!())
            };
            Some((Some(closure.inputs.len()), label))
        }
        syn::Expr::Path(path) => {
            let last = path.path.segments.last()?.ident.unraw().to_string();
            if last.contains(|c: char| c.is_uppercase()) {
                return None;
            }
            let text = path.to_token_stream().to_string().replace(' ', "");
            let label = known_function(&text).map(str::to_owned).unwrap_or(text);
            Some((None, label.to_token_stream()))
        }
        _ => None,
    }
}
/// The Elixir names of functions that `match_other_defaults?` and introspection know.
fn known_function(path: &str) -> Option<&'static str> {
    [
        ("Value::now", "DateTime.utc_now"),
        ("uuid::generate", "Ash.UUID.generate"),
        ("uuid::generate_v7", "Ash.UUIDv7.generate"),
    ]
    .into_iter()
    .find(|(known, _)| path == *known || path.ends_with(&format!("::{known}")))
    .map(|(_, name)| name)
}

fn rust_value(rust: &syn::Expr, scope: Scope) -> TokenStream {
    if let (Scope::Definition, Some((arity, label))) = (scope, function(rust)) {
        let constructor = match arity {
            None | Some(0) => "function_0",
            Some(1) => "function_1",
            Some(2) => "function_2",
            Some(_) => {
                return Error::new(rust.span(), "expected a function with at most 2 arguments")
                    .to_compile_error();
            }
        };
        let constructor = Ident::new(constructor, Span::call_site());
        return quote_spanned! {at(rust.span())=> ::ash::__private::#constructor(#label, #rust) };
    }
    let place = expr::is_place(rust);
    let rust = expr::strip_parens(rust.clone());
    if place {
        return quote_spanned! {at(rust.span())=> ::ash::__private::constant(&#rust) };
    }
    quote_spanned! {at(rust.span())=> ::ash::__private::to::<::ash::Value>(#rust) }
}
