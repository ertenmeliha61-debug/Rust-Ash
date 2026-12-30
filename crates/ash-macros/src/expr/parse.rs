//! The parser: operator precedence and literals are the ones of Elixir.

use super::{Call, Item, Node, TEMPLATES};
use crate::term::{self, Term};
use crate::util::at;
use crate::util::{self, Name, is_camel, peek_call, peek_key, peek_word};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Error, Ident, Lit, Result, Token, braced, bracketed, parenthesized, token};

impl Parse for Node {
    fn parse(input: ParseStream) -> Result<Self> {
        if input.is_empty() {
            return Err(input.error("expected an expression"));
        }
        let node = parse_binary(input, 0)?;
        if !input.is_empty() {
            return Err(unexpected(input));
        }
        Ok(node)
    }
}

fn unexpected(input: ParseStream) -> Error {
    let message = if input.peek(Token![=]) {
        "unexpected `=`, compare with `==`"
    } else if input.peek(Token![%]) {
        "unexpected `%`, use `rem(a, b)`"
    } else if input.peek(Token![?]) {
        "unexpected `?`"
    } else if input.peek(Token![&]) || input.peek(Token![|]) {
        "unexpected operator, use `and`, `or`, `&&` or `||`"
    } else if input.peek(token::Paren) {
        "only names can be called. Pin Rust expressions with `^`"
    } else if input.peek(Token![.]) {
        "invalid use of `.` in expression. Use `[]` to access nested fields"
    } else {
        "unexpected token in expression"
    };
    input.error(message)
}

/// The next infix operator: its symbol, how tight it binds on the left and on the right.
fn peek_operator(input: ParseStream) -> Option<(&'static str, u8, u8)> {
    if let Some((ident, rest)) = input.cursor().ident() {
        return Some(match ident.to_string().as_str() {
            "or" => ("or", 10, 11),
            "and" => ("and", 20, 21),
            "in" => ("in", 60, 61),
            "not" if rest.ident().is_some_and(|(next, _)| next == "in") => ("not in", 60, 61),
            _ => return None,
        });
    }
    Some(if input.peek(Token![||]) {
        ("||", 10, 11)
    } else if input.peek(Token![&&]) {
        ("&&", 20, 21)
    } else if input.peek(Token![==]) {
        ("==", 30, 31)
    } else if input.peek(Token![!=]) {
        ("!=", 30, 31)
    } else if input.peek(Token![<=]) {
        ("<=", 40, 41)
    } else if input.peek(Token![>=]) {
        (">=", 40, 41)
    } else if peek_pair(input, '<', '>') {
        ("<>", 71, 70)
    } else if peek_pair(input, '|', '>') {
        ("|>", 50, 51)
    } else if input.peek(Token![<<]) || input.peek(Token![>>]) {
        return None;
    } else if input.peek(Token![<]) {
        ("<", 40, 41)
    } else if input.peek(Token![>]) {
        (">", 40, 41)
    } else if input.peek(Token![+]) {
        ("+", 80, 81)
    } else if input.peek(Token![-]) && !input.peek(Token![->]) {
        ("-", 80, 81)
    } else if input.peek(Token![*]) {
        ("*", 90, 91)
    } else if input.peek(Token![/]) {
        ("/", 90, 91)
    } else {
        return None;
    })
}
const UNARY: u8 = 100;

/// An operator that Rust does not have. What comes out of a `macro_rules!` does not say whether its
/// characters belong together.
fn peek_pair(input: ParseStream, first: char, second: char) -> bool {
    let Some((a, rest)) = input.cursor().punct() else { return false };
    a.as_char() == first && rest.punct().is_some_and(|(b, _)| b.as_char() == second)
}
fn skip_tokens(input: ParseStream, count: usize) -> Result<Span> {
    let span = input.span();
    for _ in 0..count {
        input.parse::<proc_macro2::TokenTree>()?;
    }
    Ok(span)
}

fn parse_binary(input: ParseStream, min: u8) -> Result<Node> {
    let mut left = parse_unary(input)?;
    while let Some((op, left_power, right_power)) = peek_operator(input) {
        if left_power < min {
            break;
        }
        let puncts = match op {
            "not in" => 2,
            op if op.starts_with(|c: char| c.is_alphabetic()) => 1,
            op => op.len(),
        };
        let span = skip_tokens(input, puncts)?;
        if input.is_empty() {
            return Err(Error::new(span, format!("expected an expression after `{op}`")));
        }
        let right = parse_binary(input, right_power)?;
        left = binary(op, left, right, span)?;
    }
    Ok(left)
}
fn binary(op: &'static str, left: Node, right: Node, span: Span) -> Result<Node> {
    let (left, right) = (Box::new(left), Box::new(right));
    Ok(match op {
        "and" => Node::And(left, right),
        "or" => Node::Or(left, right),
        "not in" => Node::Not(Box::new(Node::Op("in", left, right))),
        "|>" => match *right {
            Node::Call(mut call) => {
                call.args.insert(0, *left);
                Node::Call(call)
            }
            _ => return Err(Error::new(span, "expected a function call after `|>`")),
        },
        op => Node::Op(op, left, right),
    })
}

fn parse_unary(input: ParseStream) -> Result<Node> {
    if peek_word(input, "not") || (input.peek(Token![!]) && !input.peek(Token![!=])) {
        skip_tokens(input, 1)?;
        let operand = parse_binary(input, UNARY)?;
        // `not x in list` is `not (x in list)`
        if peek_word(input, "in") {
            skip_tokens(input, 1)?;
            let list = parse_binary(input, 61)?;
            return Ok(Node::Not(Box::new(Node::Op("in", Box::new(operand), Box::new(list)))));
        }
        return Ok(Node::Not(Box::new(operand)));
    }
    if input.peek(Token![-]) {
        let minus: Token![-] = input.parse()?;
        if let Ok(Lit::Int(_) | Lit::Float(_)) = input.fork().parse::<Lit>() {
            let literal: Lit = input.parse()?;
            let value = number(&literal, Some(minus))?;
            return parse_postfix(input, Node::Value(value));
        }
        return Ok(Node::Negate(Box::new(parse_binary(input, UNARY)?)));
    }
    if input.peek(Token![+]) {
        input.parse::<Token![+]>()?;
        return parse_binary(input, UNARY);
    }
    let primary = parse_primary(input)?;
    parse_postfix(input, primary)
}

fn parse_postfix(input: ParseStream, mut node: Node) -> Result<Node> {
    while input.peek(token::Bracket) {
        let content;
        bracketed!(content in input);
        node = Node::Index(Box::new(node), Box::new(content.parse()?));
    }
    if input.peek(Token![.]) && !matches!(node, Node::Value(_)) {
        return Err(unexpected(input));
    }
    Ok(node)
}

/// A number literal as a `Value`.
pub fn number(literal: &Lit, minus: Option<Token![-]>) -> Result<TokenStream> {
    Ok(match literal {
        Lit::Int(int) if int.suffix().is_empty() => {
            quote_spanned! {at(int.span())=> ::ash::Value::Int(#minus #int) }
        }
        Lit::Float(float) if float.suffix().is_empty() => {
            quote_spanned! {at(float.span())=> ::ash::Value::Float(#minus #float) }
        }
        literal => quote_spanned! {at(literal.span())=> ::ash::Value::from(#minus #literal) },
    })
}

fn parse_primary(input: ParseStream) -> Result<Node> {
    if input.is_empty() {
        return Err(input.error("expected an expression"));
    }
    if input.peek(Token![^]) {
        input.parse::<Token![^]>()?;
        return parse_pinned(input).map(Node::Pinned);
    }
    if input.peek(Token![:]) && !input.peek(Token![::]) {
        return Ok(match term::parse_atom(input)? {
            Term::Atom(name) => Node::Atom(name),
            Term::Bool(value, _) => Node::Bool(value),
            Term::Nil(span) => Node::Nil(span),
            _ => Node::Atom(Name::new("*", input.span())),
        });
    }
    if input.peek(Token![~]) {
        return term::parse_sigil(input).map(Node::Value);
    }
    if input.peek(syn::LitBool) {
        return Ok(Node::Bool(input.parse::<syn::LitBool>()?.value));
    }
    if input.peek(syn::LitStr) {
        return interpolated(&input.parse()?);
    }
    if input.peek(Lit) {
        let literal: Lit = input.parse()?;
        return number(&literal, None).map(Node::Value);
    }
    if input.peek(token::Paren) {
        let content;
        parenthesized!(content in input);
        return content.parse();
    }
    if input.peek(token::Bracket) {
        let content;
        bracketed!(content in input);
        return Ok(Node::List(parse_items(&content)?));
    }
    if input.peek(token::Brace) {
        let content;
        braced!(content in input);
        let items = content.parse_terminated(|input| parse_binary(input, 0), Token![,])?;
        return Ok(Node::Tuple(items.into_iter().collect()));
    }
    if input.peek(Token![%]) {
        input.parse::<Token![%]>()?;
        if !input.peek(token::Brace) {
            return Err(input.error("expected `{`: maps are written as `%{key: value}`"));
        }
        let content;
        braced!(content in input);
        return Ok(Node::Map(parse_map(&content)?));
    }
    if input.peek(Token![::]) || (input.peek(Ident::peek_any) && input.peek2(Token![::])) {
        return Ok(Node::Path(syn::Path::parse_mod_style(input)?));
    }
    if input.peek(Token![&]) || input.peek(Token![|]) || input.peek(Token![||]) {
        return Err(input.error(
            "functions are only allowed as an argument of `lazy` and `fragment`. Pin other Rust \
             expressions with `^`",
        ));
    }
    if input.peek(Ident::peek_any) {
        return parse_name(input);
    }
    Err(unexpected(input))
}

fn parse_items(input: ParseStream) -> Result<Vec<Item>> {
    let mut items = vec![];
    while !input.is_empty() {
        items.push(if peek_key(input) {
            let name: Name = input.parse()?;
            input.parse::<Token![:]>()?;
            Item::Pair(name, parse_binary(input, 0)?)
        } else {
            Item::Node(parse_binary(input, 0)?)
        });
        if !input.is_empty() {
            separator(input)?;
        }
    }
    Ok(items)
}
fn separator(input: ParseStream) -> Result<()> {
    if input.peek(Token![,]) {
        input.parse::<Token![,]>()?;
        Ok(())
    } else {
        Err(unexpected(input))
    }
}
fn parse_map(input: ParseStream) -> Result<Vec<(Node, Node)>> {
    let mut items = vec![];
    while !input.is_empty() {
        let key = if peek_key(input) {
            let name: Name = input.parse()?;
            input.parse::<Token![:]>()?;
            Node::Atom(name)
        } else {
            let key = parse_binary(input, 0)?;
            if input.peek(Token![:]) {
                input.parse::<Token![:]>()?;
            } else {
                input.parse::<Token![=>]>()?;
            }
            key
        };
        items.push((key, parse_binary(input, 0)?));
        if !input.is_empty() {
            separator(input)?;
        }
    }
    Ok(items)
}

fn parse_name(input: ParseStream) -> Result<Node> {
    let mut name: Name = input.parse()?;
    let called = input.peek(token::Paren);
    match name.text.as_str() {
        "nil" => return Ok(Node::Nil(name.span)),
        "if" if !called || !is_function_if(input) => return parse_if(input),
        "cond" if input.peek(token::Brace) || peek_word(input, "do") => return parse_cond(input),
        "case" | "match" if !called && input.peek(Ident::peek_any) => {
            return Err(Error::new(
                name.span,
                "`case` expressions are not supported in Ash expressions, use `cond` instead:\n\
                 cond { role == :principal => 1, role == :teacher => 2, true => 3 }",
            ));
        }
        "expr" | "expr!" if called => {
            let content;
            parenthesized!(content in input);
            return content.parse();
        }
        text if is_camel(text) && !called && !input.peek(Token![.]) => {
            let ident = util::ident(text, name.span);
            return Ok(Node::Path(ident.into()));
        }
        _ => {}
    }
    let mut path = vec![];
    while input.peek(Token![.]) {
        input.parse::<Token![.]>()?;
        if !input.peek(Ident::peek_any) {
            return Err(
                input.error("invalid use of `.` in expression. Use `[]` to access nested fields")
            );
        }
        path.push(std::mem::replace(&mut name, input.parse()?));
    }
    if !input.peek(token::Paren) {
        return Ok(Node::Field(path, name));
    }
    let content;
    parenthesized!(content in input);
    if content.is_empty() && !path.is_empty() && name.text != "exists" {
        return Ok(Node::Field(path, name));
    }
    parse_call(path, name, &content)
}

/// Whether `if (..)` is the function form with `do:`, and not a condition in parentheses.
fn is_function_if(input: ParseStream) -> bool {
    let ahead = input.fork();
    (|| -> Result<bool> {
        let content;
        parenthesized!(content in ahead);
        while !content.is_empty() {
            if content.peek(Token![,]) {
                return Ok(true);
            }
            content.parse::<proc_macro2::TokenTree>()?;
        }
        Ok(false)
    })()
    .unwrap_or(false)
}
fn parse_block(input: ParseStream) -> Result<Node> {
    if !input.peek(token::Brace) {
        return Err(input.error("expected `{`"));
    }
    let content;
    braced!(content in input);
    content.parse()
}
fn parse_if(input: ParseStream) -> Result<Node> {
    let condition = parse_binary(input, 0)?;
    let then = parse_block(input)?;
    let otherwise = if input.peek(Token![else]) {
        input.parse::<Token![else]>()?;
        if input.peek(Token![if]) {
            input.parse::<Token![if]>()?;
            parse_if(input)?
        } else {
            parse_block(input)?
        }
    } else {
        Node::Nil(Span::call_site())
    };
    Ok(Node::If(Box::new(condition), Box::new(then), Box::new(otherwise)))
}
fn parse_cond(input: ParseStream) -> Result<Node> {
    if peek_word(input, "do") {
        return Err(input.error("write `cond { condition => value, .. }`"));
    }
    let content;
    let brace = braced!(content in input);
    let mut branches = vec![];
    while !content.is_empty() {
        let condition = parse_binary(&content, 0)?;
        if content.peek(Token![->]) {
            content.parse::<Token![->]>()?;
        } else {
            content.parse::<Token![=>]>()?;
        }
        branches.push((condition, parse_binary(&content, 0)?));
        while content.peek(Token![,]) || content.peek(Token![;]) {
            skip_tokens(&content, 1)?;
        }
    }
    if branches.is_empty() {
        return Err(Error::new(brace.span.join(), "`cond` needs at least one branch"));
    }
    let end = Node::Nil(brace.span.join());
    Ok(branches.into_iter().rev().fold(end, |otherwise, (condition, value)| {
        Node::If(Box::new(condition), Box::new(value), Box::new(otherwise))
    }))
}

fn parse_call(path: Vec<Name>, name: Name, content: ParseStream) -> Result<Node> {
    let text = name.text.clone();
    let mut call = Call { path, name, args: vec![], named: vec![] };
    if text == "fragment" && content.peek(syn::LitStr) {
        call.args.push(fragment_text(content)?);
        if !content.is_empty() {
            separator(content)?;
        }
    } else if matches!(text.as_str(), "lazy" | "fragment") && !content.peek(syn::LitStr) {
        let function: syn::Expr = content.parse().map_err(|error| {
            let hint = if text == "fragment" { FRAGMENT_HINT } else { "" };
            Error::new(
                error.span(),
                format!("`{text}` expects a Rust function or closure: {error}{hint}"),
            )
        })?;
        let label = function.to_token_stream().to_string();
        call.args.push(Node::Value(if text == "lazy" {
            quote_spanned! {at(function.span())=> ::ash::__private::lazy_function(#label, #function) }
        } else {
            quote_spanned! {at(function.span())=> ::ash::__private::fragment_function(#label, #function) }
        }));
        if !content.is_empty() {
            separator(content)?;
        }
    }
    while !content.is_empty() {
        if peek_key(content) {
            let key: Name = content.parse()?;
            content.parse::<Token![:]>()?;
            call.named.push((key, parse_binary(content, 0)?));
        } else if !call.named.is_empty() {
            return Err(content.error("positional arguments must come before named ones"));
        } else {
            call.args.push(parse_binary(content, 0)?);
        }
        if !content.is_empty() {
            separator(content)?;
        }
    }
    if text == "if" && call.path.is_empty() {
        return function_if(call);
    }
    Ok(Node::Call(call))
}
/// `if(condition, do: a, else: b)`, or `if(condition, a, b)`.
fn function_if(call: Call) -> Result<Node> {
    let span = call.name.span;
    let usage = || Error::new(span, "expected `if(condition, do: value, else: value)`");
    let mut args = call.args.into_iter();
    let condition = args.next().ok_or_else(usage)?;
    let (mut then, mut otherwise) = (args.next(), args.next());
    for (key, value) in call.named {
        match key.text.as_str() {
            "do" => then = Some(value),
            "else" => otherwise = Some(value),
            _ => return Err(util::unknown("option", &key, &["do", "else"])),
        }
    }
    Ok(Node::If(
        Box::new(condition),
        Box::new(then.ok_or_else(usage)?),
        Box::new(otherwise.unwrap_or(Node::Nil(span))),
    ))
}

/// Parses what follows a `^`, into an expression of type `Expr`.
fn parse_pinned(input: ParseStream) -> Result<TokenStream> {
    if let Some(template) = parse_template(input)? {
        return Ok(template);
    }
    let mut tokens = TokenStream::new();
    let next = |tokens: &mut TokenStream| -> Result<()> {
        input.parse::<proc_macro2::TokenTree>()?.to_tokens(tokens);
        Ok(())
    };
    while input.peek(Token![&]) || input.peek(Token![*]) {
        next(&mut tokens)?;
    }
    if input.is_empty() {
        return Err(input.error("expected a Rust expression after `^`"));
    }
    next(&mut tokens)?;
    loop {
        if input.peek(Token![::]) {
            next(&mut tokens)?;
            next(&mut tokens)?;
            if input.peek(Token![<]) {
                input.parse::<syn::AngleBracketedGenericArguments>()?.to_tokens(&mut tokens);
            } else {
                next(&mut tokens)?;
            }
        } else if input.peek(Token![.]) {
            next(&mut tokens)?;
            next(&mut tokens)?;
            if input.peek(Token![::]) {
                input.parse::<Token![::]>()?.to_tokens(&mut tokens);
                input.parse::<syn::AngleBracketedGenericArguments>()?.to_tokens(&mut tokens);
            }
        } else if input.peek(token::Paren) || input.peek(token::Bracket) || input.peek(Token![?]) {
            next(&mut tokens)?;
        } else if input.peek(Token![!]) && !input.peek(Token![!=]) {
            next(&mut tokens)?;
            next(&mut tokens)?;
        } else {
            break;
        }
    }
    let expr: syn::Expr = syn::parse2(tokens)?;
    Ok(from_rust(&expr))
}
/// Whether evaluating the expression could move a value out of something that is still needed.
pub fn is_place(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Path(_) | syn::Expr::Field(_) | syn::Expr::Index(_) => true,
        syn::Expr::Unary(unary) => matches!(unary.op, syn::UnOp::Deref(_)),
        syn::Expr::Paren(paren) => is_place(&paren.expr),
        _ => false,
    }
}
/// A Rust expression as an `Expr`.
pub fn from_rust(expr: &syn::Expr) -> TokenStream {
    let span = expr.span();
    let place = is_place(expr);
    let expr = strip_parens(expr.clone());
    match place {
        true => quote_spanned! {at(span)=> ::ash::__private::pin(&#expr) },
        false => quote_spanned! {at(span)=> ::ash::__private::to::<::ash::Expr>(#expr) },
    }
}
pub fn strip_parens(expr: syn::Expr) -> syn::Expr {
    match expr {
        syn::Expr::Paren(paren) if paren.attrs.is_empty() => *paren.expr,
        expr => expr,
    }
}

/// Parses `actor(:id)` and the other templates into an expression of type `Expr`.
pub fn parse_template(input: ParseStream) -> Result<Option<TokenStream>> {
    let Some(name) = TEMPLATES.iter().find(|name| peek_call(input, name)) else {
        return Ok(None);
    };
    let span = input.parse::<Name>()?.span;
    let content;
    parenthesized!(content in input);
    let args: Vec<Term> = content.parse_terminated(Term::parse, Token![,])?.into_iter().collect();
    let template = quote! { ::ash::expr::Template };
    let usage = |usage: &str| Error::new(span, format!("expected `{usage}`"));
    let tokens = match (*name, &args[..]) {
        ("actor", [path]) => {
            let path = path.value();
            quote! { #template::Actor(::ash::__private::template_path(#path)) }
        }
        ("context", [path]) => {
            let path = path.value();
            quote! { #template::Context(::ash::__private::template_path(#path)) }
        }
        ("tenant", []) => quote! { #template::Tenant },
        ("arg", [name]) => {
            let name = name.name()?;
            quote! { #template::Arg(#name) }
        }
        ("atomic_ref", [name]) => {
            let name = name.name()?;
            quote! { #template::AtomicRef(#name) }
        }
        ("combinations", [name]) => {
            let name = name.name()?;
            quote! { #template::Combinations(#name) }
        }
        ("previous", [name]) => {
            let name = name.name()?;
            quote! { #template::Previous(#name) }
        }
        ("ref", [name]) => {
            let name = name.expr();
            quote! { #template::Ref { path: ::std::vec![], name: ::std::sync::Arc::new(#name) } }
        }
        ("ref", [path, name]) => {
            let (path, name) = (path.expr(), name.expr());
            quote! {
                #template::Ref {
                    path: ::ash::__private::ref_path(#path),
                    name: ::std::sync::Arc::new(#name),
                }
            }
        }
        ("actor", _) => return Err(usage("actor(:field)` or `actor([:path, :to, :field])")),
        ("context", _) => return Err(usage("context(:key)` or `context([:path, :to, :key])")),
        ("tenant", _) => return Err(usage("tenant()")),
        ("ref", _) => return Err(usage("ref(:field)` or `ref([:path], :field)")),
        (name, _) => return Err(usage(&format!("{name}(:name)"))),
    };
    Ok(Some(quote_spanned! {at(span)=> ::ash::Expr::Template(#tokens) }))
}

const FRAGMENT_HINT: &str = "\n\nTo prevent SQL injection attacks, `fragment` allows only two \
    kinds of values as the first argument: a string literal without interpolation, for data layers \
    with a language of their own, or a Rust function, for data layers in memory such as `Ets`. \
    Values are inserted with question marks, as in `fragment(\"lower(?)\", ^name)`";

/// The text of a fragment, which must not be put together from values.
fn fragment_text(content: ParseStream) -> Result<Node> {
    let literal: syn::LitStr = content.parse()?;
    let text = literal.value();
    let is_raw = literal.token().to_string().starts_with('r');
    if !is_raw && text.contains("#{") || !(content.is_empty() || content.peek(Token![,])) {
        return Err(Error::new(literal.span(), format!("invalid `fragment`{FRAGMENT_HINT}")));
    }
    Ok(Node::Value(quote! { ::ash::Value::str(#text) }))
}

/// Handles `"#{first} #{last}"`.
fn interpolated(literal: &syn::LitStr) -> Result<Node> {
    let text = literal.value();
    let string = |text: &str| Node::Value(quote! { ::ash::Value::str(#text) });
    if !text.contains("#{") {
        return Ok(string(&text));
    }
    let mut parts = vec![];
    let mut rest = text.as_str();
    while let Some(start) = rest.find("#{") {
        if start > 0 {
            parts.push(string(&rest[..start]));
        }
        let body = &rest[start + 2..];
        let mut depth = 1;
        let end = body
            .char_indices()
            .find(|(_, c)| {
                depth += match c {
                    '{' => 1,
                    '}' => -1,
                    _ => 0,
                };
                depth == 0
            })
            .map(|(index, _)| index)
            .ok_or_else(|| Error::new(literal.span(), "missing `}` of an interpolation"))?;
        let inner = syn::LitStr::new(&body[..end], literal.span());
        parts.push(Node::Call(Call {
            path: vec![],
            name: Name::new("type", literal.span()),
            args: vec![inner.parse()?, Node::Atom(Name::new("string", literal.span()))],
            named: vec![],
        }));
        rest = &body[end + 1..];
    }
    if !rest.is_empty() {
        parts.push(string(rest));
    }
    let last = parts.pop().expect("there is at least one interpolation");
    Ok(parts
        .into_iter()
        .rev()
        .fold(last, |right, left| Node::Op("<>", Box::new(left), Box::new(right))))
}
