//! Code generation: every node becomes a Rust expression of type `Expr`.

use super::{AGGREGATES, Call, FUNCTIONS, Item, Node, TEMPLATES};
use crate::util::at;
use crate::util::{self, Name};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Error, Result};

impl Node {
    /// The value of a literal, as an expression of type `Value`.
    fn literal(&self) -> Option<TokenStream> {
        Some(match self {
            Node::Value(value) => value.clone(),
            Node::Nil(_) => quote! { ::ash::Value::Nil },
            Node::Bool(value) => quote! { ::ash::Value::Bool(#value) },
            Node::Atom(name) => {
                let atom = name.atom();
                quote! { ::ash::Value::Atom(#atom) }
            }
            Node::List(items) if is_keyword(items) => {
                let pairs = items.iter().map(|item| match item {
                    Item::Pair(name, node) => {
                        let (name, value) = (&name.text, node.value());
                        quote! { (#name, #value) }
                    }
                    Item::Node(_) => unreachable!("checked by is_keyword"),
                });
                quote! { ::ash::__private::keyword(::std::vec![#(#pairs),*]) }
            }
            Node::List(items) => {
                let items: Vec<_> = items.iter().map(Item::literal).collect::<Option<_>>()?;
                quote! { ::ash::__private::list(::std::vec![#(#items),*]) }
            }
            Node::Tuple(items) => {
                let items: Vec<_> = items.iter().map(Node::literal).collect::<Option<_>>()?;
                quote! { ::ash::__private::tuple(::std::vec![#(#items),*]) }
            }
            Node::Map(items) => {
                let items: Vec<_> = items
                    .iter()
                    .map(|(k, v)| {
                        let (k, v) = (k.literal()?, v.literal()?);
                        Some(quote! { (#k, #v) })
                    })
                    .collect::<Option<_>>()?;
                quote! { ::ash::__private::map(::std::vec![#(#items),*]) }
            }
            _ => return None,
        })
    }
    /// The node as an expression of type `Value`, with `Value::Expr` for anything dynamic.
    fn value(&self) -> TokenStream {
        self.literal().unwrap_or_else(|| quote! { ::ash::Value::expr(#self) })
    }
}
fn is_keyword(items: &[Item]) -> bool {
    !items.is_empty() && items.iter().all(|item| matches!(item, Item::Pair(..)))
}
impl Item {
    fn literal(&self) -> Option<TokenStream> {
        match self {
            Item::Node(node) => node.literal(),
            Item::Pair(name, node) => {
                let (name, value) = (name.atom(), node.literal()?);
                Some(quote! {
                    ::ash::__private::tuple(::std::vec![::ash::Value::Atom(#name), #value])
                })
            }
        }
    }
}

impl ToTokens for Node {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        if let Some(value) = self.literal() {
            tokens.extend(quote! { ::ash::Expr::Value(#value) });
            return;
        }
        let private = quote! { ::ash::__private };
        tokens.extend(match self {
            Node::Value(_) | Node::Nil(_) | Node::Bool(_) | Node::Atom(_) => {
                unreachable!("literals are handled above")
            }
            Node::Pinned(expr) => expr.clone(),
            Node::Field(path, name) => {
                let text = &name.text;
                if path.is_empty() {
                    quote_spanned! {at(name.span)=> ::ash::Expr::field(#text) }
                } else {
                    let path = path.iter().map(|p| &p.text);
                    quote_spanned! {at(name.span)=> ::ash::Expr::related_field(&[#(#path),*], #text) }
                }
            }
            Node::Path(path) => {
                quote_spanned! {at(path.span())=>
                    ::ash::Expr::Value(::ash::Value::Type(<#path as ::ash::types::AsType>::type_ref()))
                }
            }
            Node::Call(call) => match call.expand() {
                Ok(call) => call,
                Err(error) => {
                    let error = error.to_compile_error();
                    quote! { { #error ::ash::Expr::Value(::ash::Value::Nil) } }
                }
            },
            Node::Op(op, left, right) => {
                let call = quote! { ::ash::Expr::op(#op, #left, #right) };
                match nil_comparison(op, left, right) {
                    Some(span) => {
                        let warning = nil_warning(span);
                        quote! { { #warning #call } }
                    }
                    None => call,
                }
            }
            Node::And(left, right) => quote! { #private::and(#left, #right) },
            Node::Or(left, right) => quote! { #private::or(#left, #right) },
            Node::Not(node) => quote! { #private::not(#node) },
            Node::Negate(node) => quote! { ::ash::Expr::call("-", ::std::vec![#node]) },
            Node::Index(..) => {
                let mut keys = vec![];
                let mut node = self;
                while let Node::Index(inner, key) = node {
                    keys.push(key);
                    node = inner;
                }
                let keys = keys.into_iter().rev();
                quote! { #private::get_path(#node, ::std::vec![#(#keys),*]) }
            }
            Node::If(condition, then, otherwise) => {
                quote! { ::ash::Expr::call("if", ::std::vec![#condition, #then, #otherwise]) }
            }
            Node::List(items) => {
                let items = items.iter().map(|item| match item {
                    Item::Node(node) => node.to_token_stream(),
                    Item::Pair(name, node) => {
                        let name = name.atom();
                        quote! {
                            #private::expr_tuple(::std::vec![::ash::Expr::from(#name), #node])
                        }
                    }
                });
                quote! { #private::expr_list(::std::vec![#(#items),*]) }
            }
            Node::Tuple(items) => {
                quote! { #private::expr_tuple(::std::vec![#(#items),*]) }
            }
            Node::Map(items) => {
                let items = items.iter().map(|(k, v)| quote! { (#k, #v) });
                quote! { #private::expr_map(::std::vec![#(#items),*]) }
            }
        });
    }
}

fn nil_comparison(op: &str, left: &Node, right: &Node) -> Option<Span> {
    let span = match (left, right) {
        (Node::Nil(span), _) | (_, Node::Nil(span)) => *span,
        _ => return None,
    };
    matches!(op, "==" | "!=" | ">" | "<" | ">=" | "<=").then_some(span)
}
/// Rust has no way to emit warnings from macros but to use something that is deprecated.
fn nil_warning(span: Span) -> TokenStream {
    quote_spanned! {at(span)=>
        #[deprecated(
            note = "comparing values with `nil` will always return `false`, use `is_nil/1` instead"
        )]
        #[allow(non_upper_case_globals)]
        const comparison_with_nil: () = ();
        #[allow(clippy::let_unit_value)]
        let _ = comparison_with_nil;
    }
}

impl Call {
    fn expand(&self) -> Result<TokenStream> {
        let private = quote! { ::ash::__private };
        let name = self.name.text.as_str();
        let span = self.name.span;
        if name == "exists" {
            return self.exists();
        }
        if self.path.is_empty() {
            match (name, &self.args[..]) {
                ("parent" | "source" | "parent_expr", [expr]) if self.named.is_empty() => {
                    return Ok(quote_spanned! {at(span)=> ::ash::Expr::parent(#expr) });
                }
                ("upsert_conflict", [Node::Atom(field) | Node::Field(_, field)]) => {
                    let field = field.atom();
                    return Ok(quote_spanned! {at(span)=> ::ash::Expr::upsert_conflict(#field) });
                }
                ("upsert_conflict", _) => {
                    return Err(Error::new(span, "expected `upsert_conflict(:field)`"));
                }
                ("ci", [Node::Value(value)]) => {
                    return Ok(quote_spanned! {at(span)=>
                        ::ash::Expr::Value(#private::ci_string(#value))
                    });
                }
                ("tenant", []) => return Err(self.unpinned()),
                (_, [Node::Atom(_) | Node::List(_), ..]) if TEMPLATES.contains(&name) => {
                    return Err(self.unpinned());
                }
                _ => {}
            }
        }
        let builtin = self.path.is_empty() && FUNCTIONS.contains(&name);
        let mut args: Vec<TokenStream> = vec![];
        for (index, arg) in self.args.iter().enumerate() {
            args.push(match arg {
                Node::Path(path) if index == 0 && AGGREGATES.contains(&name) => {
                    let resource = util::resource_ref(path);
                    quote! { ::ash::Expr::resource(#resource) }
                }
                Node::Path(path) if index == 0 && name == "error" => error_kind(path),
                node if index == 1 && name == "type" => type_argument(node)?,
                node => node.to_token_stream(),
            });
        }
        let mut named = quote! { ::std::option::Option::None };
        if !self.named.is_empty() {
            if builtin {
                let pairs = self.named.iter().map(|(name, node)| {
                    let (name, value) = (&name.text, node.value());
                    quote! { (#name, #value) }
                });
                args.push(quote! {
                    ::ash::Expr::Value(#private::keyword(::std::vec![#(#pairs),*]))
                });
            } else {
                let pairs = self.named.iter().map(|(name, node)| {
                    let name = name.atom();
                    quote! { (#name, #node) }
                });
                named = quote! { ::std::option::Option::Some(::std::vec![#(#pairs),*]) };
            }
        }
        if self.path.is_empty() && (self.named.is_empty() || builtin) {
            return Ok(
                quote_spanned! {at(span)=> ::ash::Expr::call(#name, ::std::vec![#(#args),*]) },
            );
        }
        let path = self.path.iter().map(|p| &p.text);
        Ok(quote_spanned! {at(span)=>
            #private::call(&[#(#path),*], #name, ::std::vec![#(#args),*], #named)
        })
    }
    fn unpinned(&self) -> Error {
        let name = &self.name.text;
        Error::new(self.name.span, format!("`{name}` must be pinned here, write `^{name}(..)`"))
    }
    fn exists(&self) -> Result<TokenStream> {
        let span = self.name.span;
        let usage = "expected `exists(path, expression)` or `exists(Resource, expression)`";
        if let Some((name, _)) = self.named.first() {
            return Err(Error::new(name.span, usage));
        }
        let (target, condition) = match &self.args[..] {
            [target] => (target, quote! { ::ash::Expr::Value(::ash::Value::Bool(true)) }),
            [target, condition] => (target, condition.to_token_stream()),
            _ => return Err(Error::new(span, usage)),
        };
        let none = quote! { ::std::option::Option::None };
        let at_path = atoms(&self.path);
        let (path, resource) = match target {
            Node::Path(path) => {
                let resource = util::resource_ref(path);
                (quote! { ::std::vec![] }, quote! { ::std::option::Option::Some(#resource) })
            }
            Node::Field(path, name) => (atoms(path.iter().chain([name])), none),
            Node::Atom(name) => (atoms([name]), none),
            node @ (Node::List(_) | Node::Pinned(_)) => {
                (quote! { ::ash::__private::atoms(#node) }, none)
            }
            _ => return Err(Error::new(span, usage)),
        };
        Ok(quote_spanned! {at(span)=>
            ::ash::__private::exists(#at_path, #path, #resource, #condition)
        })
    }
}
fn atoms<'a>(names: impl IntoIterator<Item = &'a Name>) -> TokenStream {
    let names = names.into_iter().map(Name::atom);
    quote! { ::std::vec![#(#names),*] }
}
/// The kind in `error(InvalidAttribute, %{..})`.
fn error_kind(path: &syn::Path) -> TokenStream {
    let kind = match path.get_ident() {
        Some(ident) => quote! { ::ash::ErrorKind::#ident },
        None => path.to_token_stream(),
    };
    quote_spanned! {at(path.span())=> ::ash::Expr::from(::ash::Atom::new(#kind.name())) }
}
/// The second argument of `type`: `:string`, `{:array, :string}` or a path.
fn type_argument(node: &Node) -> Result<TokenStream> {
    fn type_ref(node: &Node) -> Option<TokenStream> {
        Some(match node {
            Node::Atom(name) => {
                let text = &name.text;
                quote_spanned! {at(name.span)=> ::ash::TypeRef::from(#text) }
            }
            Node::Path(path) => {
                quote_spanned! {at(path.span())=> <#path as ::ash::types::AsType>::type_ref() }
            }
            Node::Tuple(items) => match &items[..] {
                [Node::Atom(array), inner] if array.text == "array" => {
                    let inner = type_ref(inner)?;
                    quote! { ::ash::TypeRef::array(#inner) }
                }
                _ => return None,
            },
            _ => return None,
        })
    }
    Ok(match type_ref(node) {
        Some(type_) => quote! { ::ash::Expr::Value(::ash::Value::Type(#type_)) },
        None => node.to_token_stream(),
    })
}
