//! The steps for actions of resources, `load` and `change`.

use super::steps::{COMMON, WAIT_FOR, change_argument, define};
use super::values::{
    SIBLINGS, function, initial, load_source, map_source, named_sources, resource, source,
};
use super::{domain_now, scope};
use crate::builtins::Kind;
use crate::convert::*;
use crate::entity::{Entity, Head, Nested, Opt, Spec, comma, has_argument, taken, with};
use crate::term::{Scope, Term};
use crate::util::at;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Result, Token, token};

// ------------------------------------------------------------------------ Options of all kinds

/// Who runs an action.
const CALLER: &[Opt] = &[
    with("domain", domain_now, |domain| quote! { __e = __e.domain(#domain); }),
    with("authorize?", authorize, |value| {
        quote! {
            if let ::std::option::Option::Some(__value) = #value { __e = __e.authorize(__value); }
        }
    }),
    with("actor", source, |source| quote! { __e = __e.actor(#source); }),
    with("tenant", source, |source| quote! { __e = __e.tenant(#source); }),
    with("context", map_source, |source| quote! { __e = __e.context(#source); }),
];
/// `Option<bool>`
fn authorize(input: ParseStream) -> Result<TokenStream> {
    if crate::util::peek_word(input, "nil") {
        input.parse::<Term>()?;
        return Ok(quote! { ::std::option::Option::None::<bool> });
    }
    let value = boolean(input)?;
    Ok(quote! { ::std::option::Option::Some(#value) })
}
const UNDO: &[Opt] = &[taken("undo", undo), taken("undo_action", name)];
const LOAD: &[Opt] = &[with("load", load_source, |source| quote! { __e = __e.load(#source); })];
const INITIAL: &[Opt] = &[taken("initial", initial)];

const GUARDS: [Nested; 2] = [("guard", guard), ("where", where_)];
const ENTITIES: &[Nested] = &[GUARDS[0], GUARDS[1], WAIT_FOR];
const ENTITIES_WITH_INPUTS: &[Nested] = &[GUARDS[0], GUARDS[1], WAIT_FOR, ("inputs", inputs)];

/// `guard |arguments, context| ..`, where `arguments["input"]` is the input of the action.
fn guard(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let f = function::<2>(input)?;
    Ok(quote_spanned! {at(f.span())=> __e = __e.guard(#f); })
}
fn where_(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let f = function::<2>(input)?;
    Ok(quote_spanned! {at(f.span())=> __e = __e.where_(#f); })
}
static INPUTS: Spec =
    Spec { label: "inputs", options: &[&[taken("transform", function::<1>)]], nested: &[] };
/// `inputs %{title: input(:title)} { transform |inputs| .. }`
fn inputs(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let sources = named_sources(input)?;
    if sources.is_empty() {
        return Err(Error::new(head.span(), "expected at least one input"));
    }
    let entity = Entity::parse(head, input, &INPUTS, SIBLINGS)?;
    let names = sources.iter().map(|(name, _)| &name.text);
    let values = sources.iter().map(|(_, source)| source);
    if let Some(f) = entity.take("transform") {
        return Ok(quote! {
            __e = __e.inputs_with(
                [#((#names, ::ash::reactor::Source::from(#values))),*],
                ::ash::__private::reactor::transform_inputs(#f),
            );
        });
    }
    for (name, _) in &sources {
        scope::declare_action_input(name)?;
    }
    Ok(quote! {
        __e = __e.inputs([#((#names, ::ash::reactor::Source::from(#values))),*]);
    })
}

// --------------------------------------------------------------------------------------- Kinds

static CREATE: Spec = Spec {
    label: "create",
    options: &[
        COMMON,
        CALLER,
        UNDO,
        LOAD,
        &[
            with("initial", initial, |source| quote! { __e = __e.initial(#source); }),
            with("upsert?", boolean, |value| quote! { __e = __e.upsert(#value); }),
            with("upsert_identity", name, |name| quote! { __e = __e.upsert_identity(#name); }),
        ],
    ],
    nested: ENTITIES_WITH_INPUTS,
};
static READ: Spec =
    Spec { label: "read", options: &[COMMON, CALLER, LOAD], nested: ENTITIES_WITH_INPUTS };
const FAIL_ON_NOT_FOUND: &[Opt] =
    &[with("fail_on_not_found?", boolean, |value| quote! { __e = __e.fail_on_not_found(#value); })];
static READ_ONE: Spec = Spec {
    label: "read_one",
    options: &[COMMON, CALLER, LOAD, FAIL_ON_NOT_FOUND],
    nested: ENTITIES_WITH_INPUTS,
};
static GET: Spec = Spec {
    label: "get",
    options: &[
        COMMON,
        CALLER,
        LOAD,
        FAIL_ON_NOT_FOUND,
        &[with("by", by, |lookups| quote! { __e = __e #lookups; })],
    ],
    nested: ENTITIES_WITH_INPUTS,
};
/// `by %{id: input(:id)}`, as calls of the builder.
fn by(input: ParseStream) -> Result<TokenStream> {
    let span = input.span();
    let sources = named_sources(input)?;
    if sources.is_empty() {
        return Err(Error::new(span, "At least one lookup field must be specified in `by`."));
    }
    let names = sources.iter().map(|(name, _)| &name.text);
    let values = sources.iter().map(|(_, source)| source);
    Ok(quote! { #(.by(#names, #values))* })
}
static UPDATE: Spec = Spec {
    label: "update",
    options: &[COMMON, CALLER, UNDO, LOAD, INITIAL],
    nested: ENTITIES_WITH_INPUTS,
};
static DESTROY: Spec = Spec {
    label: "destroy",
    options: &[
        COMMON,
        CALLER,
        UNDO,
        LOAD,
        INITIAL,
        &[with("return_destroyed?", boolean, |value| {
            quote! { __e = __e.return_destroyed(#value); }
        })],
    ],
    nested: ENTITIES_WITH_INPUTS,
};
static ACTION: Spec =
    Spec { label: "action", options: &[COMMON, CALLER, UNDO], nested: ENTITIES_WITH_INPUTS };

/// An option of `Opts` with the same name.
macro_rules! bulk {
    ($name:literal, $field:ident, $convert:expr) => {
        with($name, $convert, |value| {
            quote! {
                __e = __e.options(|mut __o| {
                    __o.$field = ::std::option::Option::Some(#value);
                    __o
                });
            }
        })
    };
}
const BULK: &[Opt] = &[
    bulk!("authorize_changeset_with", authorize_changeset_with, authorize_with),
    bulk!("authorize_query_with", authorize_query_with, authorize_with),
    bulk!("batch_size", batch_size, integer),
    bulk!("max_concurrency", max_concurrency, integer),
    bulk!("notify?", notify, boolean),
    bulk!("read_action", read_action, name),
    bulk!("return_errors?", return_errors, boolean),
    bulk!("return_records?", return_records, boolean),
    bulk!("rollback_on_error?", rollback_on_error, boolean),
    bulk!("select", select, names),
    bulk!("skip_unknown_inputs", skip_unknown_inputs, accept),
    bulk!("sorted?", sorted, boolean),
    bulk!("stop_on_error?", stop_on_error, boolean),
    bulk!("transaction", transaction, bulk_transaction),
    with("timeout", timeout, |value| {
        quote! { __e = __e.options(|mut __o| { __o.timeout = #value; __o }); }
    }),
    with("success_state", success_state, |state| quote! { __e = __e.success_state(#state); }),
    with("notification_metadata", map_source, |source| {
        quote! { __e = __e.notification_metadata(#source); }
    }),
];
const ASSUME_CASTED: &[Opt] = &[bulk!("assume_casted?", assume_casted, boolean)];
/// For bulk actions on records.
const TARGETS: &[Opt] = &[
    bulk!("allow_stream_with", allow_stream_with, stream_strategy),
    bulk!("authorize_query?", authorize_query, boolean),
    bulk!("filter", filter, filter_value),
    bulk!("lock", lock, lock),
    bulk!("page", page, page),
    bulk!("strategy", strategy, bulk_strategies),
    bulk!("stream_batch_size", stream_batch_size, integer),
    bulk!("stream_with", stream_with, stream_strategy),
];
/// `PageOpts`
fn page(input: ParseStream) -> Result<TokenStream> {
    let value = input.parse::<Term>()?.value_in(Scope::Definition);
    Ok(quote! { ::ash::__private::page_opts(#value) })
}
/// `Vec<(Atom, Expr)>` from `%{score: expr(score + 1)}` or a keyword list.
fn atomic_updates(input: ParseStream) -> Result<TokenStream> {
    if !input.peek(Token![%]) {
        return assignments(input);
    }
    let term: Term = input.parse()?;
    let Term::Map(items, _) = &term else { return Err(term.error("expected a map")) };
    let pairs = items
        .iter()
        .map(|(key, value)| {
            let (name, value) = (key.name()?, value.expr_in(Scope::Definition));
            Ok(quote! { (#name, #value) })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(quote! { ::std::vec![#(#pairs),*] })
}
static BULK_CREATE: Spec = Spec {
    label: "bulk_create",
    options: &[
        COMMON,
        CALLER,
        UNDO,
        LOAD,
        INITIAL,
        BULK,
        ASSUME_CASTED,
        &[
            bulk!("upsert?", upsert, boolean),
            bulk!("upsert_identity", upsert_identity, name),
            bulk!("upsert_fields", upsert_fields, upsert_fields),
        ],
    ],
    nested: ENTITIES,
};
static BULK_UPDATE: Spec = Spec {
    label: "bulk_update",
    options: &[
        COMMON,
        CALLER,
        UNDO,
        LOAD,
        INITIAL,
        BULK,
        ASSUME_CASTED,
        TARGETS,
        &[
            bulk!("atomic_update", atomic_update, atomic_updates),
            bulk!("reuse_values?", reuse_values, boolean),
        ],
    ],
    nested: ENTITIES_WITH_INPUTS,
};
static BULK_DESTROY: Spec = Spec {
    label: "bulk_destroy",
    options: &[COMMON, CALLER, UNDO, LOAD, INITIAL, BULK, TARGETS],
    nested: ENTITIES_WITH_INPUTS,
};

/// `create :name, Resource, :action { .. }`, and the same for the other kinds.
pub fn action(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let kind = head.name.text.as_str();
    let (spec, needs_initial) = match kind {
        "create" => (&CREATE, false),
        "read" => (&READ, false),
        "read_one" => (&READ_ONE, false),
        "get" => (&GET, false),
        "update" => (&UPDATE, true),
        "destroy" => (&DESTROY, true),
        "bulk_create" => (&BULK_CREATE, true),
        "bulk_update" => (&BULK_UPDATE, true),
        "bulk_destroy" => (&BULK_DESTROY, true),
        _ => (&ACTION, false),
    };
    define(head, input, scope::Kind::Other, |step| {
        comma(input, &format!("{kind} :name, Resource, :action"))?;
        let resource = resource(&input.parse::<syn::Path>()?);
        let mut action = None;
        if has_argument(input) {
            input.parse::<Token![,]>()?;
            action = Some(name(input)?);
        }
        let mut entity = Entity::parse(head, input, spec, SIBLINGS)?;
        let required = |name: &str| {
            let example = if name == "by" { "%{id: input(:id)}" } else { "input(:name)" };
            let message = format!("`{name}` is required, as in `{name} {example}`");
            Err(Error::new(step.span, message))
        };
        if kind == "get" && !entity.has("by") {
            return required("by");
        }
        match (entity.take("undo"), entity.take("undo_action")) {
            (Some(undo), Some(action)) => {
                let undo = quote! { __e = __e.undo(#undo, #action); };
                entity.push(undo);
            }
            (Some(undo), None) if !undo.to_string().ends_with("Never") => {
                let message = "`undo_action` is required, the action that undoes this step";
                return Err(Error::new(step.span, message));
            }
            _ => {}
        }
        if let Some(action) = action {
            entity.push(quote! { __e = __e.action(#action); });
        }
        let text = &step.text;
        let function = match kind {
            "action" => quote! { ::ash::__private::reactor::generic_action },
            _ => {
                let function = head.name.ident();
                quote! { ::ash::reactor::#function }
            }
        };
        let initial = match entity.take("initial") {
            Some(initial) if needs_initial => quote! { , #initial },
            None if needs_initial => return required("initial"),
            _ => TokenStream::new(),
        };
        Ok(entity.build(quote_spanned! {at(head.span())=> #function(#text, #resource #initial) }))
    })
}

// ------------------------------------------------------------------------------- Load, change

static LOAD_STEP: Spec = Spec {
    label: "load",
    options: &[
        COMMON,
        CALLER,
        &[
            taken("transform", function::<1>),
            with("lazy?", boolean, |value| quote! { __e = __e.lazy(#value); }),
            with("reuse_values?", boolean, |value| quote! { __e = __e.reuse_values(#value); }),
            with("strict?", boolean, |value| quote! { __e = __e.strict(#value); }),
        ],
    ],
    nested: &[
        ("guard", super::steps::guard),
        ("where", super::steps::where_),
        super::steps::WAIT_FOR,
    ],
};
/// `load :name, result(:post), [:author] { strict? true }`
pub fn load(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        comma(input, "load :name, result(:post), [:author]")?;
        let records = super::values::template(input)?;
        comma(input, "load :name, result(:post), [:author]")?;
        let load = match super::values::peek_template(input) || input.peek(token::Paren) {
            true => super::values::template(input)?,
            false => crate::convert::load(input)?,
        };
        let entity = Entity::parse(head, input, &LOAD_STEP, SIBLINGS)?;
        let load = match entity.take("transform") {
            Some(f) => quote_spanned! {at(f.span())=> ::ash::__private::reactor::map(#load, #f) },
            None => load,
        };
        let text = &name.text;
        Ok(entity.build(quote! { ::ash::reactor::load(#text, #records, #load) }))
    })
}

static CHANGE: Spec = Spec {
    label: "change",
    options: &[
        COMMON,
        INITIAL,
        &[
            taken("where", validations),
            with("only_when_valid?", boolean, |value| {
                quote! { __e = __e.only_when_valid(#value); }
            }),
            with("fail_if_invalid?", boolean, |value| {
                quote! { __e = __e.fail_if_invalid(#value); }
            }),
        ],
    ],
    nested: &[("argument", change_argument), WAIT_FOR],
};
/// `change :name, set_attribute(:title, arg(:title)) { initial Post  argument :title, .. }`
pub fn change(head: &Head, input: ParseStream) -> Result<TokenStream> {
    define(head, input, scope::Kind::Other, |name| {
        comma(input, "change :name, set_attribute(:title, \"..\")")?;
        let change = Kind::Change.parse(input)?;
        let mut entity = Entity::parse(head, input, &CHANGE, SIBLINGS)?;
        if let Some(validations) = entity.take("where") {
            let validations = quote! {
                for __validation in #validations { __e = __e.where_(__validation); }
            };
            entity.push(validations);
        }
        let Some(initial) = entity.take("initial") else {
            let message = "`initial` is required, the resource or changeset to change";
            return Err(Error::new(name.span, message));
        };
        let text = &name.text;
        Ok(entity.build(quote! { ::ash::reactor::change(#text, #initial, #change) }))
    })
}
