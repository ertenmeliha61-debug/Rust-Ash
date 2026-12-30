//! Code interfaces: `define` and `define_calculation`, and the functions made from them.

use crate::convert::*;
use crate::entity::{self, Entity, Given, Head, Spec, parse_options, set, some, taken};
use crate::resource::argument_with;
use crate::term::{Item, Term};
use crate::util::at;
use crate::util::{self, Name, ident};
use proc_macro2::{Group, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use std::cell::RefCell;
use syn::parse::ParseStream;
use syn::{Error, Ident, Result, token};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ActionKind {
    Create,
    Read,
    Update,
    Destroy,
    Action,
}
impl ActionKind {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "create" => ActionKind::Create,
            "read" => ActionKind::Read,
            "update" => ActionKind::Update,
            "destroy" => ActionKind::Destroy,
            "action" => ActionKind::Action,
            _ => return None,
        })
    }
}

/// What the interfaces need to know about the rest of the resource.
#[derive(Default)]
struct Known {
    /// Name, type, and whether it returns a single record.
    actions: Vec<(String, ActionKind, bool)>,
    identities: Vec<(String, Vec<String>)>,
}
thread_local! {
    static KNOWN: RefCell<Known> = RefCell::default();
}
pub fn reset() {
    KNOWN.take();
}
pub fn declare_action(name: &str, kind: &str, get: bool) {
    if let Some(kind) = ActionKind::from_name(kind) {
        KNOWN.with(|known| known.borrow_mut().actions.push((name.to_owned(), kind, get)));
    }
}
pub fn declare_identity(name: &str, keys: Vec<String>) {
    KNOWN.with(|known| known.borrow_mut().identities.push((name.to_owned(), keys)));
}

/// The struct that gets the functions.
pub struct Host {
    pub path: syn::Path,
    pub kind: HostKind,
    /// Whether all actions of the resource are known: not in fragments and domains.
    pub complete: bool,
}
pub enum HostKind {
    Resource { domain: Option<syn::Path> },
    Domain,
}

struct Interface {
    name: Name,
    action: Name,
    /// Given with `type:`, for actions the macro can not see.
    kind: Option<ActionKind>,
    get: bool,
    get_by: Vec<Name>,
    identity: Option<Name>,
    not_found_error: bool,
    require_reference: bool,
    args: Vec<(Name, bool)>,
    functions: Vec<String>,
    namespace: Option<Name>,
    docs: Option<String>,
    definition: TokenStream,
}
struct Calculation {
    name: Name,
    args: Vec<(Name, bool)>,
    namespace: Option<Name>,
    docs: Option<String>,
    definition: TokenStream,
}

/// A `code_interface` section, or the definitions for a resource in a domain.
#[derive(Default)]
pub struct Section {
    pub domain: Option<syn::Path>,
    define: Option<TokenStream>,
    pub namespace: Option<Name>,
    interfaces: Vec<Interface>,
    calculations: Vec<Calculation>,
}

const SECTION_NAMES: &[&str] = &["define", "define_calculation", "domain", "define?", "namespace"];
const DEFINE_OPTIONS: &[&str] = &[
    "action",
    "type",
    "args",
    "not_found_error?",
    "require_reference?",
    "exclude_inputs",
    "get?",
    "get_by",
    "get_by_identity",
    "default_options",
    "namespace",
    "functions",
    "custom_input",
    "description",
];
const FUNCTIONS: &[(&str, &str)] = &[
    ("subject", "Subject"),
    ("can", "Can"),
    ("can?", "CanQuestion"),
    ("action", "Action"),
    ("action!", "ActionBang"),
];

static CUSTOM_INPUT: Spec = Spec {
    label: "custom_input",
    options: &[&[
        some("description", "description", string),
        set("constraints", "constraints", constraints),
        set("allow_nil?", "allow_nil", boolean),
        set("sensitive?", "sensitive", boolean),
        some("default", "default", default_value),
        taken("transform", transform),
    ]],
    nested: &[],
};
static TRANSFORM: Spec = Spec {
    label: "transform",
    options: &[&[taken("to", name), taken("using", function)]],
    nested: &[],
};
/// `transform { to :name  using |value| .. }`, as the two last fields of a `CustomInput`.
fn transform(input: ParseStream) -> Result<TokenStream> {
    let mut entity = Entity::default();
    if input.peek(token::Brace) || input.peek(token::Bracket) {
        let group: Group = input.parse()?;
        entity.parse_section(&group, &TRANSFORM);
    } else if util::peek_key(input) {
        let head = Head { name: Name::new("transform".to_owned(), input.span()), docs: None };
        entity = Entity::parse_bare(&head, input, &TRANSFORM)?;
    } else {
        return Err(input.error("expected `transform { to :name  using |value| .. }`"));
    }
    let option = |value: Option<&TokenStream>| match value {
        Some(value) => quote! { ::std::option::Option::Some(#value) },
        None => quote! { ::std::option::Option::None },
    };
    let to = option(entity.take("to"));
    let using = option(entity.take("using"));
    Ok(quote! { transform_to: #to, transform_using: #using, })
}
fn custom_input(head: &Head, input: ParseStream, siblings: &[&str]) -> Result<TokenStream> {
    let (argument, entity) = argument_with(head, input, &CUSTOM_INPUT, siblings)?;
    let none = quote! {
        transform_to: ::std::option::Option::None,
        transform_using: ::std::option::Option::None,
    };
    let transform = entity.take("transform").unwrap_or(&none);
    Ok(quote! {
        __e.custom_inputs.push(::ash::resource::CustomInput { argument: #argument, #transform });
    })
}

fn plain_name(input: ParseStream) -> Result<Name> {
    match input.parse::<Term>()? {
        Term::Atom(name) => Ok(name),
        other => Err(other.error("expected a name such as `:name`")),
    }
}
/// `:admin`, or `Admin`
fn namespace(input: ParseStream) -> Result<Name> {
    if input.peek(Ident) {
        let ident: Ident = input.parse()?;
        return Ok(Name::new(ident.to_string(), ident.span()));
    }
    plain_name(input)
}
fn plain_names(input: ParseStream) -> Result<Vec<Name>> {
    match input.parse::<Term>()? {
        Term::Atom(name) => Ok(vec![name]),
        Term::List(items, _) => items
            .into_iter()
            .map(|item| match item {
                Item::Term(Term::Atom(name)) => Ok(name),
                Item::Term(term) => Err(term.error("expected a name such as `:name`")),
                Item::Pair(name, _) => Err(Error::new(name.span, "expected a name")),
            })
            .collect(),
        other => Err(other.error("expected a name or a list of names")),
    }
}
fn plain_bool(input: ParseStream) -> Result<bool> {
    match input.parse::<Term>()? {
        Term::Bool(value, _) => Ok(value),
        other => Err(other.error("expected `true` or `false`")),
    }
}
/// The items of `args: [:a, {:optional, :b}]`, which can also be written as `[:a, optional: :b]`.
fn list_items(input: ParseStream) -> Result<Vec<Term>> {
    match input.parse::<Term>()? {
        Term::List(items, _) => items
            .into_iter()
            .map(|item| match item {
                Item::Term(term) => Ok(term),
                Item::Pair(name, term) => {
                    let span = name.span;
                    Ok(Term::Tuple(vec![Term::Atom(name), term], span))
                }
            })
            .collect(),
        term => Ok(vec![term]),
    }
}
fn atoms<'a>(names: impl IntoIterator<Item = &'a Name>) -> TokenStream {
    let names = names.into_iter().map(Name::atom);
    quote! { ::std::vec![#(#names),*] }
}

impl Section {
    pub fn parse(&mut self, group: &Group) {
        entity::parse_block(
            group,
            "entry of `code_interface`",
            SECTION_NAMES,
            &mut |head, input| self.entry(head, input, SECTION_NAMES),
        );
    }
    /// Parses one of `define`, `define_calculation` and the options of the section.
    pub fn entry(&mut self, head: &Head, input: ParseStream, siblings: &[&str]) -> Result<()> {
        match head.name.text.as_str() {
            "define" => {
                let interface = parse_define(head, input, siblings)?;
                self.interfaces.push(interface);
            }
            "define_calculation" => {
                let calculation = parse_define_calculation(head, input, siblings)?;
                self.calculations.push(calculation);
            }
            "domain" => {
                if util::peek_word(input, "false") {
                    input.parse::<syn::LitBool>()?;
                } else {
                    self.domain = Some(input.parse()?);
                }
            }
            "define?" => self.define = Some(boolean(input)?),
            _ => self.namespace = Some(namespace(input)?),
        }
        Ok(())
    }
    /// Fills in what is only known after the whole resource was parsed.
    pub fn finish(&mut self) {
        KNOWN.with(|known| {
            let known = known.borrow();
            for interface in &mut self.interfaces {
                if let Some((_, kind, get)) =
                    known.actions.iter().find(|(name, _, _)| *name == interface.action.text)
                {
                    interface.kind.get_or_insert(*kind);
                    interface.get |= *get && *kind == ActionKind::Read;
                }
                if let Some(identity) = &interface.identity
                    && let Some((_, keys)) =
                        known.identities.iter().find(|(name, _)| *name == identity.text)
                    && interface.get_by.is_empty()
                {
                    interface.get_by =
                        keys.iter().map(|key| Name::new(key.clone(), identity.span)).collect();
                }
            }
        });
    }
    /// Statements that add the definitions to `__e`.
    pub fn definitions(&self) -> TokenStream {
        let interfaces = self.interfaces.iter().map(|interface| &interface.definition);
        let calculations = self.calculations.iter().map(|calculation| &calculation.definition);
        let domain = self.domain.as_ref().map(|domain| {
            let domain = util::domain_ref(domain);
            quote! { __e.code_interface_domain = ::std::option::Option::Some(#domain); }
        });
        let define = self.define.as_ref().map(|define| quote! { __e.define_interface = #define; });
        quote! {
            #domain
            #define
            #(__e.interfaces.push(#interfaces);)*
            #(__e.calculation_interfaces.push(#calculations);)*
        }
    }
    /// The functions, as `impl` blocks. Domains also give the resource.
    pub fn functions(&self, host: &Host, resource: Option<&syn::Path>) -> TokenStream {
        if self.define.as_ref().is_some_and(|define| define.to_string() == "false") {
            return TokenStream::new();
        }
        let mut blocks: Vec<(Option<String>, Vec<TokenStream>)> = vec![];
        let mut add = |namespace: &Option<Name>, functions: TokenStream| {
            let namespace = namespace.as_ref().or(self.namespace.as_ref());
            let namespace = namespace.map(|name| name.text.clone());
            match blocks.iter_mut().find(|(known, _)| *known == namespace) {
                Some((_, block)) => block.push(functions),
                None => blocks.push((namespace, vec![functions])),
            }
        };
        for interface in &self.interfaces {
            match interface.functions(host, resource) {
                Ok(functions) => add(&interface.namespace, functions),
                Err(error) => entity::report(error),
            }
        }
        for calculation in &self.calculations {
            add(&calculation.namespace, calculation.function(host, resource));
        }
        blocks
            .into_iter()
            .map(|(namespace, functions)| {
                let target = match &namespace {
                    Some(name) => namespace_ident(&host.path, name).into(),
                    None => host.path.clone(),
                };
                quote! {
                    #[allow(dead_code, clippy::too_many_arguments, clippy::should_implement_trait)]
                    impl #target { #(#functions)* }
                }
            })
            .collect()
    }
    pub fn is_empty(&self) -> bool {
        self.interfaces.is_empty() && self.calculations.is_empty()
    }
    /// The names of the namespaces in use.
    pub fn namespaces(&self) -> Vec<String> {
        let own = self.interfaces.iter().map(|interface| &interface.namespace);
        let own = own.chain(self.calculations.iter().map(|calculation| &calculation.namespace));
        own.filter_map(|name| name.as_ref().or(self.namespace.as_ref()))
            .map(|name| name.text.clone())
            .collect()
    }
}
/// `namespace :admin` puts the functions of `Blog` on `BlogAdmin`.
pub fn namespace_ident(host: &syn::Path, name: &str) -> Ident {
    let name: String = name.split(['_', '.']).map(util::capitalize).collect();
    let host = host.segments.last().expect("paths are not empty");
    format_ident!("{}{name}", host.ident)
}
/// Declares the structs for namespaces.
pub fn namespace_items(
    host: &syn::Path,
    visibility: &syn::Visibility,
    mut names: Vec<String>,
) -> TokenStream {
    names.sort();
    names.dedup();
    names
        .iter()
        .map(|name| {
            let ident = namespace_ident(host, name);
            let docs =
                format!("Functions of the code interface of [`{}`].", host.to_token_stream());
            quote! {
                #[doc = #docs]
                #[derive(Clone, Copy, Debug)]
                #[allow(dead_code)]
                #visibility struct #ident;
            }
        })
        .collect()
}

fn parse_define(head: &Head, input: ParseStream, siblings: &[&str]) -> Result<Interface> {
    let name = plain_name(input)?;
    let mut interface = Interface {
        action: name.clone(),
        name,
        kind: None,
        get: false,
        get_by: vec![],
        identity: None,
        not_found_error: true,
        require_reference: true,
        args: vec![],
        functions: FUNCTIONS.iter().map(|(name, _)| (*name).to_owned()).collect(),
        namespace: None,
        docs: head.docs.clone(),
        definition: TokenStream::new(),
    };
    let mut statements = vec![];
    let mut given = Given::default();
    parse_options(input, "define", DEFINE_OPTIONS, siblings, false, &mut |head, input| {
        if head.name.text != "custom_input" {
            given.add(&head.name)?;
        }
        match head.name.text.as_str() {
            "action" => {
                interface.action = plain_name(input)?;
                let action = interface.action.atom();
                statements.push(quote! { __e.action = #action; });
            }
            "type" => {
                let kinds = ["create", "read", "update", "destroy", "action"];
                let name = plain_name(input)?;
                let kind = ActionKind::from_name(&name.text)
                    .ok_or_else(|| util::unknown("type of action", &name, &kinds))?;
                interface.kind = Some(kind);
            }
            "args" => {
                for item in list_items(input)? {
                    interface.args.push(match &item {
                        Term::Atom(name) => (name.clone(), false),
                        Term::Tuple(items, _) => match &items[..] {
                            [tag, Term::Atom(name)] if tag.is_atom("optional") => {
                                (name.clone(), true)
                            }
                            _ => return Err(item.error("expected `{:optional, :name}`")),
                        },
                        _ => return Err(item.error("expected `:name` or `{:optional, :name}`")),
                    });
                }
                let args = interface.args.iter().map(|(name, optional)| {
                    let variant =
                        format_ident!("{}", if *optional { "Optional" } else { "Required" });
                    let name = name.atom();
                    quote! { ::ash::resource::InterfaceArg::#variant(#name) }
                });
                statements.push(quote! { __e.args = ::std::vec![#(#args),*]; });
            }
            "not_found_error?" => {
                let value = plain_bool(input)?;
                interface.not_found_error = value;
                statements.push(quote! { __e.not_found_error = #value; });
            }
            "require_reference?" => {
                let value = plain_bool(input)?;
                interface.require_reference = value;
                statements.push(quote! { __e.require_reference = #value; });
            }
            "exclude_inputs" => {
                let names = names(input)?;
                statements.push(quote! { __e.exclude_inputs = #names; });
            }
            "get?" => {
                let value = plain_bool(input)?;
                interface.get |= value;
                statements.push(quote! { __e.get = #value; });
            }
            "get_by" => {
                interface.get_by = plain_names(input)?;
                interface.get = true;
                let names = atoms(&interface.get_by);
                statements.push(quote! { __e.get_by = #names; });
            }
            "get_by_identity" => {
                let name = plain_name(input)?;
                let atom = name.atom();
                interface.identity = Some(name);
                interface.get = true;
                statements
                    .push(quote! { __e.get_by_identity = ::std::option::Option::Some(#atom); });
            }
            "default_options" => {
                let options = default_options(input)?;
                statements
                    .push(quote! { __e.default_options = ::std::option::Option::Some(#options); });
            }
            "namespace" => {
                let name = namespace(input)?;
                let atom = name.atom();
                interface.namespace = Some(name);
                statements.push(quote! { __e.namespace = ::std::option::Option::Some(#atom); });
            }
            "functions" => {
                let known: Vec<&str> = FUNCTIONS.iter().map(|(name, _)| *name).collect();
                let mut variants = vec![];
                interface.functions.clear();
                for name in plain_names(input)? {
                    let (_, variant) = FUNCTIONS
                        .iter()
                        .find(|(known, _)| *known == name.text)
                        .ok_or_else(|| util::unknown("function", &name, &known))?;
                    let variant = Ident::new(variant, name.span);
                    variants.push(quote! { ::ash::resource::InterfaceFunction::#variant });
                    interface.functions.push(name.text);
                }
                statements.push(quote! { __e.functions = ::std::vec![#(#variants),*]; });
            }
            "description" => {
                let text: syn::LitStr = input.parse()?;
                interface.docs = Some(text.value());
            }
            _ => statements.push(custom_input(head, input, DEFINE_OPTIONS)?),
        }
        Ok(())
    })?;
    if interface.get && interface.require_reference {
        interface.require_reference = false;
        statements.push(quote! {
            __e.get = true;
            __e.require_reference = false;
        });
    }
    let name = interface.name.atom();
    interface.definition = quote! {{
        #[allow(unused_mut)]
        let mut __e = ::ash::resource::Interface::new(#name);
        #(#statements)*
        __e
    }};
    Ok(interface)
}
/// `load: [:author], authorize?: false` as `Opts`.
fn options(input: ParseStream) -> Result<TokenStream> {
    let mut setters = vec![];
    while !input.is_empty() {
        let name: Name = input.parse()?;
        input.parse::<syn::Token![:]>()?;
        let setter = name.ident();
        let value = match name.text.as_str() {
            "load" => load(input)?,
            "context" | "notification_metadata" => map(input)?,
            "page" => {
                let term: Term = input.parse()?;
                let value = term.value_in(crate::term::Scope::Definition);
                quote! { ::ash::__private::page_opts(#value) }
            }
            "bulk_options" if input.peek(token::Bracket) => {
                let content;
                syn::bracketed!(content in input);
                options(&content)?
            }
            "strategy" if input.peek(token::Bracket) || input.peek(syn::Token![:]) => {
                let strategies = plain_names(input)?;
                let strategies =
                    strategies.iter().map(bulk_strategy).collect::<Result<Vec<_>>>()?;
                quote! { &[#(#strategies),*] }
            }
            _ => match input.parse::<Term>()? {
                Term::Bool(value, _) => quote! { #value },
                Term::Number(number, _) => number.to_token_stream(),
                Term::Str(text) => text.to_token_stream(),
                Term::Rust(rust) => rust.to_token_stream(),
                other => {
                    let value = other.value_in(crate::term::Scope::Definition);
                    quote! { #value }
                }
            },
        };
        setters.push(quote_spanned! {at(name.span)=> .#setter(#value) });
        if !input.is_empty() {
            input.parse::<syn::Token![,]>()?;
        }
    }
    Ok(quote! { ::ash::Opts::new()#(#setters)* })
}
fn bulk_strategy(name: &Name) -> Result<TokenStream> {
    Ok(match name.text.as_str() {
        "atomic" => quote! { ::ash::resource::BulkStrategy::Atomic },
        "atomic_batches" => quote! { ::ash::resource::BulkStrategy::AtomicBatches },
        "stream" => quote! { ::ash::resource::BulkStrategy::Stream },
        _ => return Err(util::unknown("strategy", name, &["atomic", "atomic_batches", "stream"])),
    })
}
/// `[load: [:author]]`, a function that returns `Opts`, or an expression of that type.
fn default_options(input: ParseStream) -> Result<TokenStream> {
    let span = input.span();
    if input.peek(token::Bracket) {
        let content;
        syn::bracketed!(content in input);
        let options = options(&content)?;
        return Ok(quote! { ::std::sync::Arc::new(|| #options) });
    }
    let rust = crate::term::parse_rust(input)?;
    Ok(match crate::term::function(&rust) {
        Some(_) => quote_spanned! {at(span)=> ::std::sync::Arc::new(#rust) },
        None => {
            let rust = crate::expr::strip_parens(rust);
            quote_spanned! {at(span)=> ::std::sync::Arc::new(move || ::ash::__private::to::<::ash::Opts>(#rust)) }
        }
    })
}

const CALCULATION_OPTIONS: &[&str] =
    &["calculation", "exclude_inputs", "args", "namespace", "custom_input", "description"];

fn parse_define_calculation(
    head: &Head,
    input: ParseStream,
    siblings: &[&str],
) -> Result<Calculation> {
    let name = plain_name(input)?;
    let mut calculation = Calculation {
        name,
        args: vec![],
        namespace: None,
        docs: head.docs.clone(),
        definition: TokenStream::new(),
    };
    let mut statements = vec![];
    let mut given = Given::default();
    parse_options(
        input,
        "define_calculation",
        CALCULATION_OPTIONS,
        siblings,
        false,
        &mut |head, input| {
            if head.name.text != "custom_input" {
                given.add(&head.name)?;
            }
            match head.name.text.as_str() {
                "calculation" => {
                    let name = name_of(input)?;
                    statements.push(quote! { __e.calculation = #name; });
                }
                "exclude_inputs" => {
                    let names = names(input)?;
                    statements.push(quote! { __e.exclude_inputs = #names; });
                }
                "args" => {
                    let mut args = vec![];
                    let mut kinds = vec![];
                    for item in list_items(input)? {
                        let (name, optional, arg) = calculation_arg(&item)?;
                        calculation.args.push((name, optional));
                        kinds.push(kind_of_arg(&item));
                        args.push(arg);
                    }
                    distinguish(&mut calculation.args, &kinds);
                    statements.push(quote! { __e.args = ::std::vec![#(#args),*]; });
                }
                "namespace" => {
                    let name = namespace(input)?;
                    let atom = name.atom();
                    calculation.namespace = Some(name);
                    statements.push(quote! { __e.namespace = ::std::option::Option::Some(#atom); });
                }
                "description" => {
                    let text: syn::LitStr = input.parse()?;
                    calculation.docs = Some(text.value());
                }
                _ => statements.push(custom_input(head, input, CALCULATION_OPTIONS)?),
            }
            Ok(())
        },
    )?;
    let name = calculation.name.atom();
    calculation.definition = quote! {{
        #[allow(unused_mut)]
        let mut __e = ::ash::resource::CalculationInterface::new(#name);
        #(#statements)*
        __e
    }};
    Ok(calculation)
}
fn name_of(input: ParseStream) -> Result<TokenStream> {
    plain_name(input).map(|name| name.atom())
}
/// `arg` or `ref`, when it is given.
fn kind_of_arg(term: &Term) -> Option<&'static str> {
    match term {
        Term::Tuple(items, _) => match &items[..] {
            [tag, _] if tag.is_atom("arg") => Some("arg"),
            [tag, _] if tag.is_atom("ref") => Some("ref"),
            [tag, inner, ..] if tag.is_atom("optional") => kind_of_arg(inner),
            _ => None,
        },
        _ => None,
    }
}
/// An argument and a reference with the same name become `arg:name` and `ref:name`.
fn distinguish(args: &mut [(Name, bool)], kinds: &[Option<&str>]) {
    let names: Vec<String> = args.iter().map(|(name, _)| name.text.clone()).collect();
    for ((name, _), kind) in args.iter_mut().zip(kinds) {
        if let Some(kind) = kind
            && names.iter().filter(|other| **other == name.text).count() > 1
        {
            name.text = format!("{kind}:{}", name.text);
        }
    }
}
/// The name, whether it is optional, and a `CalculationInterfaceArg`.
fn calculation_arg(term: &Term) -> Result<(Name, bool, TokenStream)> {
    let path = quote! { ::ash::resource::CalculationInterfaceArg };
    match term {
        Term::Atom(name) if name.text == "_record" => {
            Ok((name.clone(), false, quote! { #path::Record }))
        }
        Term::Atom(name) => {
            let atom = name.atom();
            Ok((name.clone(), false, quote! { #path::Name(#atom) }))
        }
        Term::Tuple(items, _) => match &items[..] {
            [tag, inner] if tag.is_atom("optional") => {
                let (name, _, inner) = calculation_arg(inner)?;
                let arg = quote! { #path::Optional(::std::boxed::Box::new(#inner)) };
                Ok((name, true, arg))
            }
            [tag, inner, default] if tag.is_atom("optional") => {
                let (name, _, inner) = calculation_arg(inner)?;
                let default = default.value_in(crate::term::Scope::Definition);
                let inner = quote! { ::std::boxed::Box::new(#inner) };
                Ok((name, true, quote! { #path::OptionalWithDefault(#inner, #default) }))
            }
            [tag, Term::Atom(name)] if tag.is_atom("arg") => {
                let atom = name.atom();
                Ok((name.clone(), false, quote! { #path::Arg(#atom) }))
            }
            [tag, Term::Atom(name)] if tag.is_atom("ref") => {
                let atom = name.atom();
                Ok((name.clone(), false, quote! { #path::Ref(#atom) }))
            }
            _ => Err(term.error("expected `{:arg, :name}`, `{:ref, :name}` or `{:optional, ..}`")),
        },
        _ => Err(term.error("expected `:name`, `{:arg, :name}` or `{:ref, :name}`")),
    }
}

// ----------------------------------------------------------------------------------- Functions

/// The positional parameters, and the map of their values.
struct Params {
    declarations: Vec<TokenStream>,
    args: TokenStream,
}
fn params(args: &[(Name, bool)]) -> Params {
    let mut declarations = vec![];
    let mut statements = vec![];
    for (name, optional) in args {
        let param = match name.text.as_str() {
            "params" | "opts" | "reference" | "actor" => {
                ident(&format!("{}_", name.text), name.span)
            }
            text => {
                let text = text.trim_start_matches('_').trim_end_matches(['?', '!']);
                ident(&text.replace(':', "_"), name.span)
            }
        };
        let text = &name.text;
        if *optional {
            declarations.push(quote! { #param: ::std::option::Option<::ash::Value> });
            statements.push(quote! {
                if let ::std::option::Option::Some(value) = #param {
                    args.put(#text, value);
                }
            });
        } else {
            declarations.push(quote! { #param: impl ::std::convert::Into<::ash::Value> });
            statements.push(quote! {
                args.put(#text, ::std::convert::Into::<::ash::Value>::into(#param));
            });
        }
    }
    let args = quote! {{
        #[allow(unused_mut)]
        let mut args = ::ash::Map::new();
        #(#statements)*
        args
    }};
    Params { declarations, args }
}

/// An expression for the definition of an interface, looked up once.
fn config(
    name: &Name,
    host: &Host,
    resource: Option<&syn::Path>,
    function: &str,
    type_: TokenStream,
) -> TokenStream {
    let prefix = if resource.is_some() { "domain" } else { "resource" };
    let function = format_ident!("{prefix}_{function}");
    let text = &name.text;
    let host_path = &host.path;
    let lookup = match (&host.kind, resource) {
        (HostKind::Resource { domain }, _) => {
            let domain = match domain {
                Some(domain) => {
                    let domain = util::domain_ref(domain);
                    quote! { ::std::option::Option::Some(#domain) }
                }
                None => quote! { ::std::option::Option::None },
            };
            quote! {
                ::ash::__private::interface::#function(
                    <#host_path as ::ash::ResourceModule>::resource(), #domain, #text,
                )
            }
        }
        (HostKind::Domain, resource) => {
            let resource = util::resource_ref(resource.expect("domains give the resource"));
            quote! {
                ::ash::__private::interface::#function(
                    <#host_path as ::ash::DomainModule>::domain(), #resource, #text,
                )
            }
        }
    };
    quote! {{
        static CONFIG: ::std::sync::OnceLock<#type_> = ::std::sync::OnceLock::new();
        CONFIG.get_or_init(|| #lookup)
    }}
}

impl Interface {
    fn functions(&self, host: &Host, resource: Option<&syn::Path>) -> Result<TokenStream> {
        let action = &self.action.text;
        let conventional = |name: &str| match name {
            "action" => None,
            name => ActionKind::from_name(name),
        };
        let kind = match self.kind.or_else(|| conventional(action)) {
            Some(kind) => kind,
            None if self.get => ActionKind::Read,
            None if !host.complete => {
                return Err(Error::new(
                    self.action.span,
                    format!(
                        "the type of the action `{action}` is not known here, add one of `type: \
                         :create`, `:read`, `:update`, `:destroy` or `:action`"
                    ),
                ));
            }
            None => {
                let names = KNOWN.with(|known| {
                    known.borrow().actions.iter().map(|(name, ..)| name.clone()).collect::<Vec<_>>()
                });
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                return Err(util::unknown("action", &self.action, &names));
            }
        };
        let get = self.get;
        let base = self.name.text.trim_end_matches(['?', '!']);
        let span = self.name.span;

        // Positional parameters: the fields of `get_by` first
        let mut all: Vec<(Name, bool)> = vec![];
        let filtered = matches!(kind, ActionKind::Read | ActionKind::Update | ActionKind::Destroy);
        let mut identity = None;
        if filtered && self.get_by.is_empty() && self.identity.is_some() {
            // The keys of the identity are not known in a domain
            identity = Some(());
        } else if filtered {
            all.extend(self.get_by.iter().map(|name| (name.clone(), false)));
        }
        all.extend(self.args.iter().cloned());
        for (index, (name, _)) in all.iter().enumerate() {
            if all[..index].iter().any(|(other, _)| other.text == name.text) {
                let message = format!("the argument `{}` is given more than once", name.text);
                return Err(Error::new(name.span, message));
            }
        }
        let Params { mut declarations, mut args } = params(&all);
        if identity.is_some() {
            declarations.insert(0, quote! { identity: impl ::std::convert::Into<::ash::Value> });
            args = quote! {
                ::ash::__private::interface::with_identity(config, identity.into(), #args)
            };
        }

        let referenced =
            matches!(kind, ActionKind::Update | ActionKind::Destroy) && self.require_reference;
        let private = quote! { ::ash::__private::interface };
        let reference_type = quote! { ::ash::code_interface::Reference };
        let (reference_declaration, reference) = if referenced {
            (
                quote! { reference: impl ::std::convert::Into<#reference_type>, },
                quote! { ::std::convert::Into::<#reference_type>::into(reference) },
            )
        } else {
            (quote! {}, quote! { #reference_type::None })
        };
        let config = config(
            &self.name,
            host,
            resource,
            "config",
            quote! { ::ash::code_interface::InterfaceConfig },
        );
        let input = quote! {
            params: impl ::std::convert::Into<::ash::Map>,
            opts: impl ::std::convert::Into<::ash::Opts>,
        };
        let input_values = quote! {
            params.into(), opts.into()
        };
        let has = |function: &str| self.functions.iter().any(|name| name == function);
        let docs = self.docs.clone().unwrap_or_else(|| format!("Runs the action `{action}`."));

        let mut functions = TokenStream::new();
        if has("action") || has("action!") {
            let function = ident(base, span);
            let (returns, convert) = match kind {
                ActionKind::Create => (quote! { ::ash::Record }, "into_record"),
                // Without a reference it runs on everything that matches the `query` option
                ActionKind::Update | ActionKind::Destroy if !referenced && !get => {
                    (quote! { ::ash::BulkResult }, "into_bulk")
                }
                ActionKind::Read | ActionKind::Update if get && !self.not_found_error => {
                    (quote! { ::std::option::Option<::ash::Record> }, "into_optional_record")
                }
                ActionKind::Read if get => (quote! { ::ash::Record }, "into_record"),
                ActionKind::Read => (quote! { ::ash::page::Results }, "into_records"),
                ActionKind::Update => (quote! { ::ash::Record }, "into_record"),
                ActionKind::Destroy => {
                    (quote! { ::std::option::Option<::ash::Record> }, "into_optional_record")
                }
                ActionKind::Action if self.name.text.ends_with('?') => {
                    (quote! { bool }, "into_bool")
                }
                ActionKind::Action => (quote! { ::ash::Value }, "into_value"),
            };
            let convert = format_ident!("{convert}");
            functions.extend(quote_spanned! {at(span)=>
                #[doc = #docs]
                pub fn #function(
                    #reference_declaration #(#declarations,)* #input
                ) -> ::ash::Result<#returns> {
                    let config = #config;
                    ::ash::code_interface::call(config, #reference, #args, #input_values)?
                        .#convert()
                }
            });
            let many = ident(&format!("{base}_many"), span);
            if kind == ActionKind::Read && !get {
                let stream = ident(&format!("{base}_stream"), span);
                let docs = format!("Runs the action `{action}`, reading the records in batches.");
                functions.extend(quote_spanned! {at(span)=>
                    #[doc = #docs]
                    pub fn #stream(
                        #(#declarations,)* #input
                    ) -> ::ash::Result<
                        ::std::boxed::Box<
                            dyn ::std::iter::Iterator<Item = ::ash::Result<::ash::Record>>
                                + ::std::marker::Send,
                        >,
                    > {
                        let config = #config;
                        let mut opts: ::ash::Opts = opts.into();
                        opts.stream = ::std::option::Option::Some(true);
                        ::ash::code_interface::call(
                            config, #reference_type::None, #args, params.into(), opts,
                        )?
                        .into_stream()
                    }
                });
            } else if kind == ActionKind::Create {
                let docs = format!("Runs the action `{action}` for several inputs.");
                functions.extend(quote_spanned! {at(span)=>
                    #[doc = #docs]
                    pub fn #many(
                        #(#declarations,)*
                        inputs: impl ::std::iter::IntoIterator<Item = impl ::std::convert::Into<::ash::Map>>,
                        opts: impl ::std::convert::Into<::ash::Opts>,
                    ) -> ::ash::Result<::ash::BulkResult> {
                        let config = #config;
                        let inputs = inputs.into_iter().map(::std::convert::Into::into).collect();
                        ::ash::code_interface::call_many(config, #args, inputs, opts.into())?
                            .into_bulk()
                    }
                });
            } else if referenced {
                let docs = format!(
                    "Runs the action `{action}` on several records, given as a list of records or \
                     identifiers, or as a query."
                );
                functions.extend(quote_spanned! {at(span)=>
                    #[doc = #docs]
                    pub fn #many(
                        #reference_declaration #(#declarations,)* #input
                    ) -> ::ash::Result<::ash::BulkResult> {
                        let config = #config;
                        let reference: #reference_type = #reference;
                        ::ash::code_interface::call(
                            config, #private::many(reference), #args, #input_values,
                        )?
                        .into_bulk()
                    }
                });
            }
        }
        if has("subject") {
            let (prefix, returns, convert) = match kind {
                ActionKind::Read => ("query", quote! { ::ash::Query }, "into_query"),
                ActionKind::Action => ("input", quote! { ::ash::ActionInput }, "into_action_input"),
                _ => ("changeset", quote! { ::ash::Changeset }, "into_changeset"),
            };
            let function = ident(&format!("{prefix}_to_{base}"), span);
            let convert = format_ident!("{convert}");
            let docs = format!("The {prefix} for the action `{action}`, without running it.");
            functions.extend(quote_spanned! {at(span)=>
                #[doc = #docs]
                pub fn #function(
                    #reference_declaration #(#declarations,)* #input
                ) -> #returns {
                    let config = #config;
                    #private::subject(
                        ::ash::code_interface::subject(
                            config, #reference, #args, #input_values,
                        ),
                        ::ash::Subject::#convert,
                    )
                }
            });
        }
        if has("can") || has("can?") {
            let function = ident(&format!("can_{base}"), span);
            let docs = format!("Whether the actor is allowed to run the action `{action}`.");
            functions.extend(quote_spanned! {at(span)=>
                #[doc = #docs]
                pub fn #function(
                    actor: impl ::std::convert::Into<::ash::Value>,
                    #reference_declaration #(#declarations,)* #input
                ) -> ::ash::Result<bool> {
                    let config = #config;
                    #private::can(
                        config, actor.into(), #reference, #args, #input_values,
                    )
                }
            });
        }
        Ok(functions)
    }
}

impl Calculation {
    fn function(&self, host: &Host, resource: Option<&syn::Path>) -> TokenStream {
        let Params { declarations, args } = params(&self.args);
        let function = ident(self.name.text.trim_end_matches(['?', '!']), self.name.span);
        let config = config(
            &self.name,
            host,
            resource,
            "calculation_config",
            quote! { ::ash::__private::interface::CalculationConfig },
        );
        let docs = self
            .docs
            .clone()
            .unwrap_or_else(|| format!("Evaluates the calculation `{}`.", self.name.text));
        let (returns, convert) = match self.name.text.ends_with('?') {
            true => (quote! { bool }, quote! { .and_then(::ash::code_interface::predicate) }),
            false => (quote! { ::ash::Value }, quote! {}),
        };
        quote_spanned! {at(self.name.span)=>
            #[doc = #docs]
            pub fn #function(
                #(#declarations,)*
                opts: impl ::std::convert::Into<::ash::Opts>,
            ) -> ::ash::Result<#returns> {
                let config = #config;
                ::ash::code_interface::calculate(
                    config.domain, config.resource, &config.interface, #args, opts.into(),
                )#convert
            }
        }
    }
}

/// Parses `resource Post { define .. }` options of a domain. Returns the section and the options.
pub fn parse_reference(head: &Head, input: ParseStream, siblings: &[&str]) -> Result<Section> {
    let mut section = Section::default();
    const NAMES: &[&str] = &["define", "define_calculation", "namespace"];
    parse_options(input, &head.name.text, NAMES, siblings, false, &mut |head, input| {
        section.entry(head, input, NAMES)
    })?;
    Ok(section)
}
