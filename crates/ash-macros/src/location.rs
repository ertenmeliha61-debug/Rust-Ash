//! Where something is in the source code, and its text.
//!
//! `Span::join` does not work on stable, so the text is cut out of the file, from the first token to the
//! last one.

use proc_macro2::{LineColumn, Span, TokenStream};
use quote::quote;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use syn::buffer::Cursor;

struct File {
    path: PathBuf,
    text: String,
    /// Where each line starts.
    lines: Vec<usize>,
}
impl File {
    fn offset(&self, at: LineColumn) -> Option<usize> {
        let start = *self.lines.get(at.line.checked_sub(1)?)?;
        // Columns count characters
        let mut chars = self.text[start..].char_indices().map(|(index, _)| index);
        let end = self.text.len() - start;
        Some(start + chars.nth(at.column).unwrap_or(end))
    }
    fn slice(&self, from: LineColumn, to: LineColumn) -> Option<&str> {
        self.text.get(self.offset(from)?..self.offset(to)?)
    }
}
thread_local! {
    /// The file of the last definition: a file often has several.
    static FILE: RefCell<Option<Rc<File>>> = const { RefCell::new(None) };
}
fn file(span: Span) -> Option<Rc<File>> {
    let path = span.local_file()?;
    if let Some(file) = FILE.with_borrow(|file| file.clone().filter(|file| file.path == path)) {
        return Some(file);
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let starts = text.match_indices('\n').map(|(index, _)| index + 1);
    let lines = std::iter::once(0).chain(starts).collect();
    let file = Rc::new(File { path, text, lines });
    FILE.set(Some(file.clone()));
    Some(file)
}

/// The text between two places in the same input. `None` when the tokens were not written next to each
/// other, which happens when another macro makes the definition.
fn text(mut from: Cursor, to: Cursor) -> Option<String> {
    let file = file(from.span())?;
    let start = from.span().start();
    let mut end = start;
    while from != to {
        let (token, next) = from.token_tree()?;
        let span = token.span();
        if span.start() != end {
            let between = file.slice(end, span.start())?.trim_start();
            if !(between.is_empty() || between.starts_with("//") || between.starts_with("/*")) {
                return None;
            }
        }
        (end, from) = (span.end(), next);
    }
    file.slice(start, end).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// An `Option<Location>` expression for what is written between two places.
pub fn location(from: Cursor, to: Cursor) -> TokenStream {
    let (line, code) = match text(from, to) {
        Some(text) => {
            let line = u32::try_from(from.span().start().line).unwrap_or_default();
            // Not in release builds: nobody expects the source code in a binary
            let code = quote! {
                if ::std::cfg!(debug_assertions) {
                    ::std::option::Option::Some(#text)
                } else {
                    ::std::option::Option::None
                }
            };
            (quote! { #line }, code)
        }
        None => (quote! { ::std::line!() }, quote! { ::std::option::Option::None }),
    };
    quote! {
        ::std::option::Option::Some(::ash::Location {
            file: ::std::file!(),
            line: #line,
            code: #code,
        })
    }
}
