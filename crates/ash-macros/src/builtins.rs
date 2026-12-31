//! The built in changes, validations, preparations and checks. This table is the only place that
//! knows them: names, positional parameters, and whether they take options.

use crate::expr;
use crate::term::{self, Item, Scope, Term};
use crate::util::at;
use crate::util::{self, Name, peek_call, peek_key};
use proc_macro2::TokenStream;
use quote::{ToTokens, quote, quote_spanned};
use syn::parse::{ParseStream, Parser};
use syn::spanned::Spanned;
use syn::{Error, Ident, Result, Token, parenthesized};

/// A positional parameter, and the Rust type that is passed for it.
#[derive(Clone, Copy)]
enum Param {
    /// `Atom`
    Name,
    /// `Vec<Atom>`; a single name is wrapped
    Names,
    /// `Expr`: a value, template or expression
    Value,
    /// `Expr`, where a keyword list is a filter
    Filter,
    /// A string literal, or any Rust expression
    Text,
    /// `LockType`
    Lock,
    /// A closure or the path of a function
    Function,
    /// `LoadStatement`
    Load,
    /// `Arc<dyn Validation>`
    Validation,
    /// `Vec<Arc<dyn Validation>>`
    Validations,
    /// `ResourceRef`
    Resource,
    /// `Vec<ResourceRef>`; a single resource is wrapped
    Resources,
    /// `SignalsRef`
    Signals,
    /// `Keyword`, where single names have an empty keyword list as value
    Conditions,
}
use Param::*;

struct Builtin {
    /// As written in definitions.
    name: &'static str,
    /// The Rust function.
    function: &'static str,
    params: &'static [Param],
    /// Which of the parameters may be missing. It is passed as an `Option`.
    optional: Option<usize>,
    /// Whether the last parameter is `opts: Keyword`.
    opts: bool,
}
const fn plain(name: &'static str, params: &'static [Param]) -> Builtin {
    Builtin { name, function: name, params, optional: None, opts: false }
}
const fn with_opts(name: &'static str, params: &'static [Param]) -> Builtin {
    Builtin { opts: true, ..plain(name, params) }
}

/// The entities that can be written with built ins.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Change,
    Validation,
    Preparation,
    /// A preparation of a generic action, whose functions take the input instead of a query.
    InputPreparation,
    Check,
}

static CHANGES: &[Builtin] = &[
    with_opts("after_action", &[Function]),
    with_opts("after_transaction", &[Function]),
    with_opts("atomic_set", &[Name, Value]),
    with_opts("atomic_update", &[Name, Value]),
    with_opts("before_action", &[Function]),
    with_opts("before_transaction", &[Function]),
    with_opts("cascade_destroy", &[Name]),
    with_opts("cascade_update", &[Name]),
    Builtin { optional: Some(0), ..plain("debug_log", &[Name]) },
    plain("ensure_selected", &[Names]),
    plain("filter", &[Filter]),
    with_opts("get_and_lock", &[Lock]),
    with_opts("get_and_lock_for_update", &[]),
    with_opts("increment", &[Name]),
    plain("load", &[Load]),
    Builtin { optional: Some(1), ..with_opts("manage_relationship", &[Name, Name]) },
    plain("optimistic_lock", &[Name]),
    plain("prevent_change", &[Name]),
    with_opts("relate_actor", &[Name]),
    plain("select", &[Names]),
    with_opts("set_attribute", &[Name, Value]),
    plain("set_context", &[Value]),
    plain("set_new_attribute", &[Name, Value]),
    plain("update_change", &[Name, Function]),
];
static VALIDATIONS: &[Builtin] = &[
    with_opts("absent", &[Names]),
    plain("action_is", &[Names]),
    plain("all", &[Validations]),
    plain("any", &[Validations]),
    plain("argument_does_not_equal", &[Name, Value]),
    plain("argument_equals", &[Name, Value]),
    plain("argument_in", &[Name, Value]),
    plain("attribute_does_not_equal", &[Name, Value]),
    plain("attribute_equals", &[Name, Value]),
    plain("attribute_in", &[Name, Value]),
    with_opts("attributes_absent", &[Names]),
    with_opts("attributes_present", &[Names]),
    with_opts("byte_size", &[Name]),
    with_opts("changing", &[Name]),
    with_opts("compare", &[Name]),
    plain("confirm", &[Name, Name]),
    plain("data_one_of", &[Name, Value]),
    Builtin { function: "matches", ..plain("match", &[Name, Text]) },
    plain("negate", &[Validation]),
    with_opts("numericality", &[Name]),
    plain("one_of", &[Name, Value]),
    plain("pre_flight_authorization", &[]),
    with_opts("present", &[Names]),
    plain("required", &[Names]),
    with_opts("string_length", &[Name]),
];
static PREPARATIONS: &[Builtin] = &[
    plain("after_action", &[Function]),
    plain("before_action", &[Function]),
    with_opts("build", &[]),
    plain("set_context", &[Value]),
];
static INPUT_PREPARATIONS: &[Builtin] = &[
    Builtin { function: "after_generic_action", ..plain("after_action", &[Function]) },
    Builtin { function: "before_generic_action", ..plain("before_action", &[Function]) },
    with_opts("build", &[]),
    plain("set_context", &[Value]),
];
static CHECKS: &[Builtin] = &[
    plain("accessing_from", &[Resource, Name]),
    plain("action", &[Names]),
    plain("action_type", &[Names]),
    plain("actor_absent", &[]),
    plain("actor_attribute_equals", &[Name, Value]),
    plain("actor_present", &[]),
    plain("always", &[]),
    with_opts("can_read", &[Names]),
    plain("changing_attributes", &[Conditions]),
    plain("changing_relationship", &[Name]),
    plain("changing_relationships", &[Names]),
    plain("context_equals", &[Names, Value]),
    Builtin { optional: Some(0), ..plain("filtering_on", &[Names, Name]) },
    plain("just_created_with_action", &[Name]),
    plain("loading", &[Name]),
    plain("matches", &[Text, Function]),
    plain("never", &[]),
    Builtin { function: "private_action", ..plain("private_action?", &[]) },
    with_opts("relates_to_actor_via", &[Names]),
    plain("relating_to_actor", &[Name]),
    plain("resource", &[Resources]),
    plain("selecting", &[Name]),
    plain("signal_in", &[Signals, Name]),
];

impl Kind {
    fn builtins(self) -> &'static [Builtin] {
        match self {
            Kind::Change => CHANGES,
            Kind::Validation => VALIDATIONS,
            Kind::Preparation => PREPARATIONS,
            Kind::InputPreparation => INPUT_PREPARATIONS,
            Kind::Check => CHECKS,
        }
    }
    fn module(self) -> TokenStream {
        match self {
            Kind::Change => quote! { ::ash::resource::change::builtins },
            Kind::Validation => quote! { ::ash::resource::validation::builtins },
            Kind::Preparation | Kind::InputPreparation => {
                quote! { ::ash::resource::preparation::builtins }
            }
            Kind::Check => quote! { ::ash::policy::checks },
        }
    }
    fn label(self) -> &'static str {
        match self {
            Kind::Change => "change",
            Kind::Validation => "validation",
            Kind::Preparation | Kind::InputPreparation => "preparation",
            Kind::Check => "check",
        }
    }
    /// The helper that makes one out of a function.
    fn wrap_function(self, arity: Option<usize>, function: &syn::Expr) -> Result<TokenStream> {
        let helper = match self {
            Kind::Change => quote! { ::ash::resource::change::change_fn },
            Kind::Validation => quote! { ::ash::resource::validation::validation_fn },
            Kind::Preparation => quote! { ::ash::resource::preparation::preparation_fn },
            Kind::InputPreparation => {
                quote! { ::ash::resource::preparation::input_preparation_fn }
            }
            Kind::Check => {
                return Err(Error::new(
                    function.span(),
                    "functions are wrapped as `matches(\"description\", |actor, context| ..)`",
                ));
            }
        };
        if arity.is_some_and(|arity| arity != 2) {
            let expected = match self {
                Kind::Change => {
                    "expected a function of two arguments: the changeset and the context"
                }
                Kind::Validation => {
                    "expected a function of two arguments: the subject and the context"
                }
                Kind::InputPreparation => {
                    "expected a function of two arguments: the input and the context"
                }
                _ => "expected a function of two arguments: the query and the context",
            };
            return Err(Error::new(function.span(), expected));
        }
        Ok(quote_spanned! {at(function.span())=> #helper(#function) })
    }

    /// Parses a built in, a struct, a function or an expression. The result implements
    /// `IntoChange`, `IntoValidation`, `IntoPreparation` or `Into<CheckRef>`.
    pub fn parse(self, input: ParseStream) -> Result<TokenStream> {
        if input.peek(Token![:]) {
            return Err(input.error(format!(
                "expected a {0}: a built in, a Rust path such as `My{1}`, or a struct with its \
                 fields, `{{My{1}, limit: 10}}`",
                self.label(),
                self.label()[..1].to_uppercase() + &self.label()[1..],
            )));
        }
        if self == Kind::Check {
            let pinned = input.peek(Token![^]);
            if pinned || peek_call(input, "expr") || peek_template(input) {
                let expr = input.parse::<Term>()?.expr_in(Scope::Definition);
                return Ok(quote! { ::ash::policy::checks::expression(#expr) });
            }
        }
        if let Some(builtin) = self.parse_builtin(input)? {
            return Ok(builtin);
        }
        let rust = term::parse_implementation(input)?;
        check_fields(&rust, input)?;
        Ok(match term::function(&rust) {
            Some((arity, _)) => self.wrap_function(arity, &rust)?,
            None if self == Kind::Check => {
                let rust = expr::strip_parens(rust);
                quote_spanned! {at(rust.span())=> {
                    #[allow(unused_imports)]
                    use ::ash::__private::check::{ViaCheck as _, ViaFilterCheck as _, ViaSimpleCheck as _};
                    (&&&::ash::__private::check::Candidate::new(#rust)).check_ref()
                }}
            }
            None => expr::strip_parens(rust).to_token_stream(),
        })
    }
    /// The shared form: `Arc<dyn Change>`, `CheckRef` and so on.
    pub fn parse_shared(self, input: ParseStream) -> Result<TokenStream> {
        let tokens = self.parse(input)?;
        Ok(match self {
            Kind::Change => quote! { ::ash::resource::change::IntoChange::into_change(#tokens) },
            Kind::Validation => {
                quote! { ::ash::resource::validation::IntoValidation::into_validation(#tokens) }
            }
            Kind::Preparation | Kind::InputPreparation => {
                quote! { ::ash::resource::preparation::IntoPreparation::into_preparation(#tokens) }
            }
            Kind::Check => quote! { ::ash::policy::CheckRef::from(#tokens) },
        })
    }
    /// One or a list, as a `Vec` of the shared form.
    pub fn parse_list(self, input: ParseStream) -> Result<TokenStream> {
        if !input.peek(syn::token::Bracket) {
            let one = self.parse_shared(input)?;
            return Ok(quote! { ::std::vec![#one] });
        }
        let content;
        syn::bracketed!(content in input);
        let mut items = vec![];
        while !content.is_empty() {
            items.push(self.parse_shared(&content)?);
            if !content.is_empty() {
                content.parse::<Token![,]>()?;
            }
        }
        Ok(quote! { ::std::vec![#(#items),*] })
    }

    fn parse_builtin(self, input: ParseStream) -> Result<Option<TokenStream>> {
        let ahead = input.fork();
        let Ok(name) = ahead.parse::<Name>() else { return Ok(None) };
        if !ahead.peek(syn::token::Paren) {
            // `actor_present` instead of `actor_present()`
            if self.builtins().iter().any(|b| b.name == name.text) {
                let message = format!("`{0}` is called with parentheses: `{0}(..)`", name.text);
                return Err(Error::new(name.span, message));
            }
            return Ok(None);
        }
        let Some(builtin) = self.builtins().iter().find(|b| b.name == name.text) else {
            // Any other call is Rust. When it can not be, it is a misspelled built in.
            if input.fork().call(syn::Expr::parse_without_eager_brace).is_ok() {
                return Ok(None);
            }
            let names: Vec<&str> = self.builtins().iter().map(|b| b.name).collect();
            let is_misspelled = util::suggestion(&name.text, &names).is_some();
            if !is_misspelled && let Ok(call) = named_call(&name, &ahead) {
                input.parse::<Name>()?;
                input.parse::<proc_macro2::Group>()?;
                // `.input_with(|_, order| ..)`
                let mut more = quote! {};
                while input.peek(Token![.]) {
                    input.parse::<Token![.]>()?;
                    let (name, args): (Ident, proc_macro2::Group) =
                        (input.parse()?, input.parse()?);
                    more.extend(quote! { .#name #args });
                }
                return Ok(Some(quote! { #call #more }));
            }
            return Err(util::unknown(self.label(), &name, &names));
        };
        input.parse::<Name>()?;
        let content;
        parenthesized!(content in input);
        let module = self.module();
        // `set_context` also takes a function of the subject
        if name.text == "set_context" {
            let function = match self {
                Kind::InputPreparation => quote! { set_input_context_with },
                _ => quote! { set_context_with },
            };
            let ahead = content.fork();
            if let Ok(Term::Rust(rust)) = ahead.parse::<Term>()
                && ahead.is_empty()
                && term::function(&rust).is_some()
            {
                content.parse::<Term>()?;
                return Ok(Some(quote_spanned! {at(name.span)=> #module::#function(#rust) }));
            }
        }
        let args = builtin.parse_args(&name, &content)?;
        let function = Ident::new(builtin.function, name.span);
        Ok(Some(quote_spanned! {at(name.span)=> #module::#function(#(#args),*) }))
    }
}
/// What is after the name in `run_later(:send_receipt, wait: 60)`, which is a function of the application or an
/// extension: `run_later(atom!("send_receipt")).wait(60)`. `unique: true` is `.unique()`.
fn named_call(function: &Name, input: ParseStream) -> Result<TokenStream> {
    let content;
    parenthesized!(content in input);
    let (mut args, mut options) = (vec![], vec![]);
    while !content.is_empty() {
        let option = match peek_key(&content) {
            true => {
                let name = content.parse::<Name>()?;
                content.parse::<Token![:]>()?;
                Some(name.ident())
            }
            false => None,
        };
        let term = content.parse::<Term>()?;
        let value = match term {
            Term::Bool(true, _) if option.is_some() => quote! {},
            Term::Rust(rust) | Term::Number(rust, _) => rust.to_token_stream(),
            Term::Str(text) => text.to_token_stream(),
            Term::Bool(value, _) => quote! { #value },
            Term::Atom(name) => name.atom(),
            other => other.value_in(Scope::Definition),
        };
        match option {
            Some(name) => options.push(quote! { .#name(#value) }),
            None if options.is_empty() => args.push(value),
            None => return Err(content.error("arguments without a name come first")),
        }
        if !content.is_empty() {
            content.parse::<Token![,]>()?;
        }
    }
    let name = function.ident();
    Ok(quote_spanned! {at(function.span)=> #name(#(#args),*) #(#options)* })
}
/// `MyChange { limit: 10 }` would be a path with a block of options.
fn check_fields(rust: &syn::Expr, input: ParseStream) -> Result<()> {
    const OPTIONS: &[&str] = &["where", "on", "message", "description", "error_expr"];
    let (syn::Expr::Path(path), true) = (rust, input.peek(syn::token::Brace)) else {
        return Ok(());
    };
    let block: proc_macro2::Group = input.fork().parse()?;
    let first = |block: ParseStream| {
        let field = peek_key(block).then(|| block.parse::<Name>()).transpose()?;
        block.parse::<TokenStream>()?;
        Ok(field)
    };
    match first.parse2(block.stream())? {
        Some(field) if !field.text.ends_with('?') && !OPTIONS.contains(&&*field.text) => {
            let path = path.to_token_stream();
            let message =
                format!("fields of a struct are written as `{{{path}, {}: ..}}`", field.text);
            Err(Error::new(field.span, message))
        }
        _ => Ok(()),
    }
}
fn peek_template(input: ParseStream) -> bool {
    ["actor", "arg", "context", "tenant"].iter().any(|name| peek_call(input, name))
}

impl Builtin {
    fn usage(&self) -> String {
        let params = self.params.iter().enumerate().map(|(index, param)| {
            let name = match param {
                Name => ":name",
                Names => "[:names]",
                Value => "value",
                Filter => "expr(..)",
                Text => "\"text\"",
                Lock => ":for_update",
                Function => "|..| ..",
                Load => "[:load]",
                Validation => "validation",
                Validations => "[validations]",
                Resource | Resources => "Resource",
                Signals => "SignalModule",
                Conditions => "[:names, name: [to: value]]",
            };
            if self.optional == Some(index) { format!("[{name}]") } else { name.to_owned() }
        });
        let mut params: Vec<String> = params.collect();
        if self.opts {
            params.push("option: ..".to_owned());
        }
        format!("{}({})", self.name, params.join(", "))
    }
    fn parse_args(&self, name: &Name, input: ParseStream) -> Result<Vec<TokenStream>> {
        // Split into arguments first, to know whether the optional one was given
        // Conditions are a single argument that is written like options
        let is_conditions = matches!(self.params, [Conditions]);
        let mut count = usize::from(is_conditions && !input.is_empty());
        let ahead = input.fork();
        while !is_conditions && !ahead.is_empty() && !peek_key(&ahead) {
            count += 1;
            while !ahead.is_empty() && !ahead.peek(Token![,]) {
                ahead.parse::<proc_macro2::TokenTree>()?;
            }
            ahead.parse::<Option<Token![,]>>()?;
        }
        // Commas between the parameters of closures
        let has_function = self.params.iter().any(|p| matches!(p, Function));
        let required = self.params.len() - usize::from(self.optional.is_some());
        let error = || {
            let message = format!("wrong number of arguments, expected `{}`", self.usage());
            Error::new(name.span, message)
        };
        if count < required {
            return Err(error());
        }
        let skip = if count < self.params.len() { self.optional } else { None };

        let none = quote! { ::std::option::Option::None };
        let mut args = vec![];
        for (index, param) in self.params.iter().enumerate() {
            if skip == Some(index) {
                args.push(none.clone());
                continue;
            }
            let value = param.parse(input)?;
            args.push(if self.optional == Some(index) {
                quote! { ::std::option::Option::Some(#value) }
            } else {
                value
            });
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        if self.opts {
            let items = term::parse_items(input)?;
            args.push(match &items[..] {
                [] => quote! { ::ash::Keyword::new() },
                // The whole list of options in brackets
                [Item::Term(list @ Term::List(..))] => list.keyword(Scope::Definition)?,
                _ if term::is_keyword(&items) => {
                    Term::List(items, name.span).keyword(Scope::Definition)?
                }
                _ => return Err(error()),
            });
        } else if !input.is_empty() {
            if has_function || !peek_key(input) {
                return Err(error());
            }
            let message = format!("`{}` has no options, expected `{}`", self.name, self.usage());
            return Err(input.error(message));
        }
        Ok(args)
    }
}
impl Param {
    fn parse(self, input: ParseStream) -> Result<TokenStream> {
        match self {
            Param::Name => input.parse::<Term>()?.name(),
            Param::Names => input.parse::<Term>()?.names(),
            Param::Value => Ok(input.parse::<Term>()?.expr_in(Scope::Definition)),
            Param::Filter => crate::convert::filter_value(input),
            Param::Text => match input.parse::<Term>()? {
                Term::Str(text) => Ok(text.to_token_stream()),
                Term::Rust(rust) => Ok(rust.to_token_stream()),
                other => Err(other.error("expected a string")),
            },
            Param::Lock => crate::convert::lock(input),
            Param::Function => {
                let rust = term::parse_rust(input)?;
                Ok(rust.to_token_stream())
            }
            Param::Load => crate::convert::load(input),
            Param::Validation => Kind::Validation.parse_shared(input),
            Param::Validations => Kind::Validation.parse_list(input),
            Param::Resource => Ok(util::resource_ref(&input.parse::<syn::Path>()?)),
            Param::Resources => crate::convert::resources(input),
            Param::Signals => Ok(crate::convert::signals_ref(&input.parse::<syn::Path>()?)),
            Param::Conditions => conditions(input),
        }
    }
}
/// `[:title, status: [to: :closed]]`
fn conditions(input: ParseStream) -> Result<TokenStream> {
    let items = if input.peek(syn::token::Bracket) {
        let content;
        syn::bracketed!(content in input);
        term::parse_items(&content)?
    } else {
        term::parse_items(input)?
    };
    let pairs = items
        .iter()
        .map(|item| {
            let (name, value) = match item {
                Item::Pair(name, term) => (name.atom(), term.value_in(Scope::Definition)),
                Item::Term(term) => {
                    (term.name()?, quote! { ::ash::Value::keyword(::ash::Keyword::new()) })
                }
            };
            Ok(quote! { (#name, #value) })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(quote! { ::ash::Keyword(::std::vec![#(#pairs),*]) })
}
