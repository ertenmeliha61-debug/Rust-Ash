//! Helpers shared by all parsers: names, errors with suggestions, and paths.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Error, Ident, Result, Token};

/// The span for generated code: errors in it are shown at `span`, but it still counts as the result
/// of a macro, so that lints for hand written code do not apply.
pub fn at(span: Span) -> Span {
    Span::call_site().located_at(span)
}

/// A name as Elixir writes it: an identifier that may end in `?` or `!`. Rust keywords are fine.
#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
    /// Written as `:"any text"`.
    pub quoted: bool,
}
impl Name {
    pub fn new(text: impl Into<String>, span: Span) -> Self {
        Name { text: text.into(), span, quoted: false }
    }
    /// The interned name, as an `Atom` expression.
    pub fn atom(&self) -> TokenStream {
        let text = &self.text;
        quote_spanned! {at(self.span)=> ::ash::Atom::new(#text) }
    }
    /// The name without its suffix, as a Rust identifier.
    pub fn ident(&self) -> Ident {
        ident(self.text.trim_end_matches(['?', '!']), self.span)
    }
}
impl Parse for Name {
    fn parse(input: ParseStream) -> Result<Self> {
        let ident = input.call(Ident::parse_any)?;
        let mut text = ident.unraw().to_string();
        if input.peek(Token![?]) {
            input.parse::<Token![?]>()?;
            text.push('?');
        } else if input.peek(Token![!]) && !input.peek(Token![!=]) {
            input.parse::<Token![!]>()?;
            text.push('!');
        }
        Ok(Name::new(text, ident.span()))
    }
}

/// An identifier for any text, raw when it is a Rust keyword.
pub fn ident(text: &str, span: Span) -> Ident {
    match syn::parse_str::<Ident>(text) {
        Ok(_) => Ident::new(text, span),
        Err(_) if matches!(text, "self" | "Self" | "super" | "crate" | "_") => {
            Ident::new(&format!("{text}_"), span)
        }
        Err(_) => Ident::new_raw(text, span),
    }
}

/// Whether the next token is the given identifier or keyword.
pub fn peek_word(input: ParseStream, word: &str) -> bool {
    input.cursor().ident().is_some_and(|(ident, _)| ident == word)
}
/// Whether the next tokens are `name:`, `name?:` or `name!:`, and not `name::`.
pub fn peek_key(input: ParseStream) -> bool {
    let ahead = input.fork();
    ahead.parse::<Name>().is_ok() && ahead.peek(Token![:]) && !ahead.peek(Token![::])
}
/// Whether the next tokens are the word followed by parentheses.
pub fn peek_call(input: ParseStream, word: &str) -> bool {
    peek_word(input, word) && input.peek2(syn::token::Paren)
}

/// Whether the text looks like the name of a type or a module: `Post`, but not `MAX` or `now`.
pub fn is_camel(text: &str) -> bool {
    text.starts_with(|c: char| c.is_uppercase())
        && (text.len() == 1 || text.contains(|c: char| c.is_lowercase()))
}

/// `create` as `Create`.
pub fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// `Lazy` reference to a resource.
pub fn resource_ref(path: &impl ToTokens) -> TokenStream {
    quote! { ::ash::ResourceRef::Lazy(<#path as ::ash::ResourceModule>::resource) }
}
/// `Lazy` reference to a domain.
pub fn domain_ref(path: &impl ToTokens) -> TokenStream {
    quote! { ::ash::DomainRef::Lazy(<#path as ::ash::DomainModule>::domain) }
}

/// The number of insertions, deletions, substitutions and swaps of neighbours.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let mut best = (rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]))
                .min(rows[i - 1][j] + 1)
                .min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}
/// The candidate that was probably meant.
pub fn suggestion<'a>(text: &str, candidates: &[&'a str]) -> Option<&'a str> {
    let plain = |s: &str| s.trim_end_matches(['?', '!']).to_lowercase();
    candidates
        .iter()
        .map(|c| (distance(&plain(text), &plain(c)), *c))
        .filter(|(d, c)| *d <= 1.max(c.len().min(text.len()) / 3))
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}
/// "unknown option `pubic?` of attribute, did you mean `public?`? Expected one of ..".
pub fn unknown(what: &str, name: &Name, candidates: &[&str]) -> Error {
    let mut message = format!("unknown {what} `{}`", name.text);
    if let Some(candidate) = suggestion(&name.text, candidates) {
        message.push_str(&format!(", did you mean `{candidate}`?"));
    }
    if !candidates.is_empty() {
        let list: Vec<String> = candidates.iter().map(|c| format!("`{c}`")).collect();
        message.push_str(&format!("\nexpected one of: {}", list.join(", ")));
    }
    Error::new(name.span, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_similar_names() {
        assert_eq!(suggestion("allow_nil", &["allow_nil?", "public?"]), Some("allow_nil?"));
        assert_eq!(suggestion("pubic?", &["allow_nil?", "public?"]), Some("public?"));
        assert_eq!(suggestion("attribut", &["attribute", "timestamps"]), Some("attribute"));
        assert_eq!(suggestion("zebra", &["attribute", "timestamps"]), None);
    }
    #[test]
    fn parses_names() {
        let name: Name = syn::parse_str("allow_nil?").unwrap();
        assert_eq!(name.text, "allow_nil?");
        let name: Name = syn::parse_str("type").unwrap();
        assert_eq!(name.ident().to_string(), "r#type");
    }
}
