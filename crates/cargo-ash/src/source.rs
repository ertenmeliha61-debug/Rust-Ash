//! Reads Rust source files: the modules, imports and definitions in them.

use crate::definition::{Definition, Kind, compact};
use crate::text::{Edit, apply, line_start};
use crate::{Error, Result};
use proc_macro2::{TokenStream, TokenTree};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::Path;
use syn::spanned::Spanned;

/// A module that is written in a file: the file itself, or `mod x { .. }` in it.
#[derive(Debug, Default)]
pub struct SourceModule {
    /// The path of an inline module inside of its file, empty for the file.
    pub inline_path: Vec<String>,
    pub children: Vec<ChildModule>,
    /// The names that `use` brings into the module, with their paths as written.
    pub imports: BTreeMap<String, Vec<String>>,
    /// The names of items and definitions.
    pub items: Vec<String>,
    /// The definitions, without the path of the module.
    pub definitions: Vec<Definition>,
    /// Implemented traits, with the types that implement them.
    pub implementations: Vec<(String, String)>,
    /// `mod x;` and `use ..;` of the module, to add more of them.
    statements: Vec<Statement>,
    first_item: Option<usize>,
}
#[derive(Debug)]
pub struct ChildModule {
    pub name: String,
    pub is_inline: bool,
    /// `#[path = ".."]`
    pub path: Option<String>,
}
#[derive(Debug, PartialEq)]
enum StatementKind {
    Module,
    PublicUse,
    Use,
}
#[derive(Debug)]
struct Statement {
    kind: StatementKind,
    /// What the statements of a kind are sorted by: the path.
    path: String,
    range: Range<usize>,
}

/// Parses a file. The first module is the file itself.
pub fn parse(text: &str, file: &Path) -> Result<Vec<SourceModule>> {
    let parsed = syn::parse_file(text).map_err(|error| {
        let position = error.span().start();
        let (line, column) = (position.line, position.column + 1);
        Error::new(format!("Could not read {}:{line}:{column}: {error}", file.display()))
    })?;
    let mut modules = vec![];
    read_module(&parsed.items, vec![], file, &mut modules);
    Ok(modules)
}

fn read_module(items: &[syn::Item], path: Vec<String>, file: &Path, all: &mut Vec<SourceModule>) {
    let mut module = SourceModule { inline_path: path.clone(), ..Default::default() };
    module.first_item = items.first().map(|item| item.span().byte_range().start);
    let position = all.len();
    all.push(SourceModule::default());
    for item in items {
        let statement = |kind, path| Statement { kind, path, range: item.span().byte_range() };
        match item {
            syn::Item::Mod(child) => {
                if child.attrs.iter().any(is_test) {
                    continue;
                }
                let name = child.ident.to_string().trim_start_matches("r#").to_owned();
                match &child.content {
                    Some((_, items)) => {
                        let path = path.iter().chain([&name]).cloned().collect();
                        read_module(items, path, file, all);
                    }
                    None => module.statements.push(statement(StatementKind::Module, name.clone())),
                }
                module.children.push(ChildModule {
                    name,
                    is_inline: child.content.is_some(),
                    path: child.attrs.iter().find_map(path_attribute),
                });
            }
            syn::Item::Use(import) => {
                let text = compact(quote_tokens(&import.tree));
                let kind = match import.vis {
                    syn::Visibility::Inherited => StatementKind::Use,
                    _ => StatementKind::PublicUse,
                };
                module.statements.push(statement(kind, text));
                read_imports(&import.tree, &mut vec![], &mut module.imports);
            }
            syn::Item::Macro(call) => {
                let macro_name = call.mac.path.segments.last().map(|s| s.ident.to_string());
                let Some(kind) = macro_name.as_deref().and_then(Kind::of_macro) else { continue };
                let delimiters = match &call.mac.delimiter {
                    syn::MacroDelimiter::Paren(token) => &token.span,
                    syn::MacroDelimiter::Brace(token) => &token.span,
                    syn::MacroDelimiter::Bracket(token) => &token.span,
                };
                let body =
                    delimiters.open().byte_range().end..delimiters.close().byte_range().start;
                let tokens = call.mac.tokens.clone();
                let definition = Definition::parse(kind, tokens, body, &path, file.to_path_buf());
                if let Some(definition) = definition {
                    module.items.push(definition.name.clone());
                    module.definitions.push(definition);
                }
            }
            syn::Item::Impl(implementation) => {
                let type_ = match &*implementation.self_ty {
                    syn::Type::Path(path) => path.path.segments.last(),
                    _ => None,
                };
                let trait_ = implementation.trait_.as_ref().and_then(|t| t.1.segments.last());
                if let (Some(trait_), Some(type_)) = (trait_, type_) {
                    let names = (trait_.ident.to_string(), type_.ident.to_string());
                    module.implementations.push(names);
                }
            }
            other => module.items.extend(item_name(other)),
        }
    }
    all[position] = module;
}
fn quote_tokens(tree: &syn::UseTree) -> Vec<TokenTree> {
    let mut tokens = TokenStream::new();
    quote::ToTokens::to_tokens(tree, &mut tokens);
    tokens.into_iter().collect()
}
fn is_test(attribute: &syn::Attribute) -> bool {
    attribute.path().is_ident("cfg")
        && attribute.parse_args::<syn::Ident>().is_ok_and(|condition| condition == "test")
}
fn path_attribute(attribute: &syn::Attribute) -> Option<String> {
    let syn::Meta::NameValue(meta) = &attribute.meta else { return None };
    let syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(path), .. }) = &meta.value else {
        return None;
    };
    meta.path.is_ident("path").then(|| path.value())
}
fn read_imports(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    imports: &mut BTreeMap<String, Vec<String>>,
) {
    let mut bind = |name: String, last: String, prefix: &[String]| {
        // `use a::{self}` is `use a`
        let path = prefix.iter().cloned().chain((last != "self").then_some(last)).collect();
        imports.insert(name, path);
    };
    match tree {
        syn::UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            read_imports(&path.tree, prefix, imports);
            prefix.pop();
        }
        syn::UseTree::Name(name) => {
            let last = name.ident.to_string();
            let bound = if last == "self" { prefix.last().cloned() } else { Some(last.clone()) };
            bind(bound.unwrap_or_default(), last, prefix);
        }
        syn::UseTree::Rename(rename) => {
            bind(rename.rename.to_string(), rename.ident.to_string(), prefix);
        }
        syn::UseTree::Group(group) => {
            for tree in &group.items {
                read_imports(tree, prefix, imports);
            }
        }
        syn::UseTree::Glob(_) => {}
    }
}
fn item_name(item: &syn::Item) -> Option<String> {
    Some(match item {
        syn::Item::Struct(item) => item.ident.to_string(),
        syn::Item::Enum(item) => item.ident.to_string(),
        syn::Item::Trait(item) => item.ident.to_string(),
        syn::Item::Type(item) => item.ident.to_string(),
        syn::Item::Union(item) => item.ident.to_string(),
        _ => return None,
    })
}

impl SourceModule {
    /// Whether there is a `use` with exactly this path.
    pub fn has_import(&self, path: &str) -> bool {
        self.statements.iter().any(|s| s.kind != StatementKind::Module && s.path == path)
    }
    /// Adds `pub mod name;`.
    pub fn declare_module(&self, text: &str, name: &str) -> String {
        self.add_statement(text, StatementKind::Module, name, &format!("pub mod {name};"))
    }
    /// Adds `use path;` or `pub use path;`.
    pub fn import(&self, text: &str, path: &str, is_public: bool) -> String {
        if is_public {
            self.add_statement(text, StatementKind::PublicUse, path, &format!("pub use {path};"))
        } else {
            self.add_statement(text, StatementKind::Use, path, &format!("use {path};"))
        }
    }
    /// Removes `use path::name;`, but not public ones, and not `use path::{name, other};`.
    pub fn remove_import(&self, text: &str, name: &str) -> String {
        let mut imports = self.statements.iter().filter(|s| s.kind == StatementKind::Use);
        let Some(import) = imports.find(|s| s.path.rsplit("::").next() == Some(name)) else {
            return text.to_owned();
        };
        let rest = &text[import.range.end..];
        let end = import.range.end + rest.find('\n').map_or(rest.len(), |at| at + 1);
        let start = line_start(text, import.range.start);
        apply(text, vec![Edit { range: start..end, text: String::new() }])
    }
    /// Adds a statement next to the ones of its kind. Modules come first, then public imports.
    fn add_statement(&self, text: &str, kind: StatementKind, path: &str, code: &str) -> String {
        let same: Vec<&Statement> = self.statements.iter().filter(|s| s.kind == kind).collect();
        let after = |statement: &Statement| -> Edit {
            let end = text[statement.range.end..].find('\n');
            match end {
                Some(end) => Edit::insert(statement.range.end + end + 1, &format!("{code}\n")),
                None => Edit::insert(text.len(), &format!("\n{code}\n")),
            }
        };
        let edit = if let Some(next) = same.iter().find(|s| sort_key(&s.path) > sort_key(path)) {
            Edit::insert(line_start(text, next.range.start), &format!("{code}\n"))
        } else if let Some(last) = same.last() {
            after(last)
        } else {
            let earlier = match kind {
                StatementKind::Module => &[][..],
                StatementKind::PublicUse => &[StatementKind::Module],
                StatementKind::Use => &[StatementKind::Module, StatementKind::PublicUse],
            };
            match self.statements.iter().rfind(|s| earlier.contains(&s.kind)) {
                Some(last) => {
                    let mut edit = after(last);
                    edit.text.insert(0, '\n');
                    edit
                }
                None => match self.first_item {
                    Some(at) => Edit::insert(line_start(text, at), &format!("{code}\n\n")),
                    None if text.trim().is_empty() => Edit::insert(0, &format!("{code}\n")),
                    None => Edit::insert(text.len(), &format!("\n{code}\n")),
                },
            }
        };
        apply(text, vec![edit])
    }
}
/// How often each identifier occurs in a text.
pub fn identifiers(text: &str) -> HashMap<String, usize> {
    fn count(tokens: TokenStream, counts: &mut HashMap<String, usize>) {
        for token in tokens {
            match token {
                TokenTree::Ident(ident) => *counts.entry(ident.to_string()).or_default() += 1,
                TokenTree::Group(group) => count(group.stream(), counts),
                _ => {}
            }
        }
    }
    let mut counts = HashMap::new();
    if let Ok(tokens) = text.parse() {
        count(tokens, &mut counts);
    }
    counts
}
/// The order of rustfmt: `self`, `super` and `crate` come first.
fn sort_key(path: &str) -> (usize, &str) {
    let first = path.split("::").next().unwrap_or_default();
    let group = ["self", "super", "crate"].iter().position(|root| *root == first).unwrap_or(3);
    (group, path)
}
