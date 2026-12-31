//! Actions, and what they are made of: changes, validations, preparations, pipelines and so on.

use super::fields::{ARGUMENT, argument_with, filter};
use crate::builtins::Kind;
use crate::convert::*;
use crate::entity::{
    Entity, Head, Nested, Opt, Spec, comma, has_argument, located, set, some, taken,
};
use crate::interface;
use crate::term::{self, Item, Term};
use crate::util;
use crate::util::at;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Ident, Result, Token};

// ------------------------------------------------------------------------- Steps of an action

static CHANGE_OPTIONS: &[Opt] = &[
    set("only_when_valid?", "only_when_valid", boolean),
    some("description", "description", string),
    set("where", "where_", validations),
    set("always_atomic?", "always_atomic", boolean),
];
static VALIDATE_OPTIONS: &[Opt] = &[
    taken("error_expr", expression),
    set("where", "where_", validations),
    set("only_when_valid?", "only_when_valid", boolean),
    some("message", "message", string),
    some("description", "description", string),
    set("before_action?", "before_action", boolean),
    set("always_atomic?", "always_atomic", boolean),
];
static PREPARE_OPTIONS: &[Opt] = &[
    set("on", "on", on),
    set("where", "where_", validations),
    set("only_when_valid?", "only_when_valid", boolean),
];
static ON: &[Opt] = &[set("on", "on", on)];
static ACTION_CHANGE: Spec = Spec { label: "change", options: &[CHANGE_OPTIONS], nested: &[] };
static GLOBAL_CHANGE: Spec = Spec { label: "change", options: &[CHANGE_OPTIONS, ON], nested: &[] };
static ACTION_VALIDATE: Spec =
    Spec { label: "validate", options: &[VALIDATE_OPTIONS], nested: &[] };
static GLOBAL_VALIDATE: Spec =
    Spec { label: "validate", options: &[VALIDATE_OPTIONS, ON], nested: &[] };
static PREPARE: Spec = Spec { label: "prepare", options: &[PREPARE_OPTIONS], nested: &[] };
static PIPE_THROUGH: Spec =
    Spec { label: "pipe_through", options: &[&[set("where", "where_", validations)]], nested: &[] };
static EMIT: Spec = Spec {
    label: "emit",
    options: &[&[
        set("phase", "phase", signal_phase),
        set("fields", "fields", mapping),
        set("values", "values", assignments),
        set("where", "where_", validations),
        set("dynamic?", "dynamic", boolean),
        some("description", "description", string),
    ]],
    nested: &[],
};
/// What can follow a step.
const STEP_SIBLINGS: &[&str] = &[
    "change",
    "validate",
    "prepare",
    "pipe_through",
    "emit",
    "argument",
    "metadata",
    "pagination",
    "accept",
    "upsert_identity",
    "multitenancy",
    "get_by",
    "atomic_upgrade_with",
    "minimum_bulk_strategy",
    "upsert_fields",
    "skip_unknown_inputs",
    "returns",
];

fn change_def(head: &Head, input: ParseStream, spec: &Spec) -> Result<TokenStream> {
    let change = Kind::Change.parse(input)?;
    let mut entity = Entity::parse(head, input, spec, STEP_SIBLINGS)?;
    entity.push(head.locate(input));
    Ok(entity.build(quote! { ::ash::resource::ChangeDef::new(#change) }))
}
fn validation_def(head: &Head, input: ParseStream, spec: &Spec) -> Result<TokenStream> {
    let expression = util::peek_call(input, "expr");
    let validation =
        if expression { expression_term(input)? } else { Kind::Validation.parse(input)? };
    let mut entity = Entity::parse(head, input, spec, STEP_SIBLINGS)?;
    entity.push(head.locate(input));
    let validation = match (expression, entity.take("error_expr")) {
        (true, Some(error)) => quote! {
            ::ash::resource::validation::builtins::expression(#validation, #error)
        },
        (true, None) => {
            return Err(Error::new(
                head.span(),
                "`error_expr` is required when using an expression validation",
            ));
        }
        (false, _) => validation,
    };
    Ok(entity.build(quote! { ::ash::resource::ValidationDef::new(#validation) }))
}
fn expression_term(input: ParseStream) -> Result<TokenStream> {
    crate::convert::expression(input)
}
fn preparation_def(head: &Head, input: ParseStream, mut kind: Kind) -> Result<TokenStream> {
    let start = input.fork();
    let mut preparation = kind.parse(input)?;
    let mut entity = Entity::parse(head, input, &PREPARE, STEP_SIBLINGS)?;
    entity.push(head.locate(input));
    // Global preparations can be for generic actions only
    let types = entity.take("on").map(ToString::to_string).unwrap_or_default();
    if kind == Kind::Preparation && types.contains("Action") && !types.contains("Read") {
        kind = Kind::InputPreparation;
        preparation = kind.parse(&start)?;
    }
    start.parse::<TokenStream>()?;
    Ok(entity.build(quote! { ::ash::resource::PreparationDef::new(#preparation) }))
}
fn step(kind: &str, value: TokenStream) -> TokenStream {
    let kind = Ident::new(kind, proc_macro2::Span::call_site());
    quote! { __e.steps.push(::ash::resource::ActionStep::#kind(#value)); }
}
fn action_change(head: &Head, input: ParseStream) -> Result<TokenStream> {
    change_def(head, input, &ACTION_CHANGE).map(|change| step("Change", change))
}
fn action_validate(head: &Head, input: ParseStream) -> Result<TokenStream> {
    validation_def(head, input, &ACTION_VALIDATE).map(|validation| step("Validation", validation))
}
fn action_prepare(head: &Head, input: ParseStream) -> Result<TokenStream> {
    preparation_def(head, input, Kind::Preparation)
        .map(|preparation| step("Preparation", preparation))
}
fn generic_prepare(head: &Head, input: ParseStream) -> Result<TokenStream> {
    preparation_def(head, input, Kind::InputPreparation)
        .map(|preparation| step("Preparation", preparation))
}
fn pipe_through(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let names = names(input)?;
    let entity = Entity::parse(head, input, &PIPE_THROUGH, STEP_SIBLINGS)?;
    let pipe = entity.build(quote! {
        ::ash::resource::PipeThrough { names: #names, where_: ::std::vec![] }
    });
    Ok(step("PipeThrough", pipe))
}
pub fn emit_def(head: &Head, input: ParseStream, siblings: &[&str]) -> Result<TokenStream> {
    let module = signals_ref(&input.parse::<syn::Path>()?);
    comma(input, "emit SignalModule, :signal")?;
    let signal = name(input)?;
    let mut entity = Entity::parse(head, input, &EMIT, siblings)?;
    entity.push(head.locate(input));
    Ok(entity.build(quote! { ::ash::resource::Emit::new(#module, #signal) }))
}
fn emit(head: &Head, input: ParseStream) -> Result<TokenStream> {
    emit_def(head, input, STEP_SIBLINGS).map(|emit| step("Emit", emit))
}

// ------------------------------------------------------------------------------------- Actions

static METADATA: Spec = Spec {
    label: "metadata",
    options: &[&[
        set("constraints", "constraints", constraints),
        some("description", "description", string),
        set("allow_nil?", "allow_nil", boolean),
        some("default", "default", default_value),
    ]],
    nested: &[],
};
static PAGINATION: Spec = Spec {
    label: "pagination",
    options: &[&[
        set("keyset?", "keyset", boolean),
        set("offset?", "offset", boolean),
        set("via_data_layer?", "via_data_layer", via_data_layer),
        some("default_limit", "default_limit", integer),
        set("countable", "countable", countable),
        some("max_page_size", "max_page_size", integer),
        some("stable_sort", "stable_sort", sort),
        set("required?", "required", boolean),
        set("paginate_by_default?", "paginate_by_default", boolean),
    ]],
    nested: &[],
};
static ACTION_OPTIONS: &[Opt] = &[
    set("primary?", "primary", boolean),
    some("description", "description", string),
    set("labels", "labels", labels),
    some("transaction?", "transaction", boolean),
    set("touches_resources", "touches_resources", resources),
    set("skip_unknown_inputs", "skip_unknown_inputs", accept),
    set("public?", "public", boolean),
];
static WRITE_OPTIONS: &[Opt] = &[
    set("multitenancy", "multitenancy", multitenancy_mode),
    some("accept", "accept", accept),
    some("action_select", "action_select", names),
    set("require_attributes", "require_attributes", names),
    set("allow_nil_input", "allow_nil_input", names),
    set("delay_global_validations?", "delay_global_validations", boolean),
    set("skip_global_validations?", "skip_global_validations", boolean),
    some("error_handler", "error_handler", error_handler),
    set("notifiers", "notifiers", modules),
];
static ATOMIC_OPTIONS: &[Opt] = &[
    set("require_atomic?", "require_atomic", boolean),
    set("atomic_upgrade?", "atomic_upgrade", boolean),
    set("atomic_upgrade_with", "atomic_upgrade_with", optional_name),
    set("minimum_bulk_strategy", "minimum_bulk_strategy", optional_bulk_strategy),
];
static WRITE_NESTED: &[Nested] = &[
    ("change", action_change),
    ("validate", action_validate),
    ("pipe_through", pipe_through),
    ("emit", emit),
    ("argument", argument),
    ("metadata", metadata),
];
static CREATE: Spec = Spec {
    label: "create",
    options: &[
        ACTION_OPTIONS,
        WRITE_OPTIONS,
        &[
            located("manual", "manual", "run_location", manual_create),
            set("upsert?", "upsert", boolean),
            some("upsert_identity", "upsert_identity", name),
            some("upsert_fields", "upsert_fields", upsert_fields),
            some("upsert_condition", "upsert_condition", filter_value),
            set("return_skipped_upsert?", "return_skipped_upsert", boolean),
            set("allow_post_action_authorization?", "allow_post_action_authorization", boolean),
        ],
    ],
    nested: WRITE_NESTED,
};
static UPDATE: Spec = Spec {
    label: "update",
    options: &[
        ACTION_OPTIONS,
        WRITE_OPTIONS,
        ATOMIC_OPTIONS,
        &[located("manual", "manual", "run_location", manual_update)],
    ],
    nested: WRITE_NESTED,
};
static DESTROY: Spec = Spec {
    label: "destroy",
    options: &[
        ACTION_OPTIONS,
        WRITE_OPTIONS,
        ATOMIC_OPTIONS,
        &[
            located("manual", "manual", "run_location", manual_destroy),
            set("soft?", "soft", boolean),
        ],
    ],
    nested: WRITE_NESTED,
};
static READ: Spec = Spec {
    label: "read",
    options: &[
        ACTION_OPTIONS,
        &[
            located("manual", "manual", "run_location", manual_read),
            set("get?", "get", boolean),
            some("modify_query", "modify_query", function),
            set("get_by", "get_by", names),
            set("timeout", "timeout", timeout),
            set("multitenancy", "multitenancy", multitenancy_mode),
            set("skip_global_validations?", "skip_global_validations", boolean),
        ],
    ],
    nested: &[
        ("argument", argument),
        ("prepare", action_prepare),
        ("validate", action_validate),
        ("pipe_through", pipe_through),
        ("pagination", pagination),
        ("metadata", metadata),
        ("filter", filter),
    ],
};
static ACTION: Spec = Spec {
    label: "action",
    options: &[
        ACTION_OPTIONS,
        &[
            some("returns", "returns", type_ref),
            set("constraints", "constraints", constraints),
            set("allow_nil?", "allow_nil", boolean),
            located("run", "run", "run_location", action_implementation),
            some("error_handler", "error_handler", error_handler),
            set("multitenancy", "multitenancy", multitenancy_mode),
            set("skip_global_validations?", "skip_global_validations", boolean),
        ],
    ],
    nested: &[
        ("argument", argument),
        ("prepare", generic_prepare),
        ("validate", action_validate),
        ("pipe_through", pipe_through),
        ("emit", emit),
    ],
};
pub static ACTIONS: Spec = Spec {
    label: "actions",
    options: &[&[some("default_accept", "default_accept", accept)]],
    nested: &[
        ("defaults", defaults),
        ("create", action),
        ("read", action),
        ("update", action),
        ("destroy", action),
        ("action", action),
    ],
};

fn argument(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let (argument, _) = argument_with(head, input, &ARGUMENT, STEP_SIBLINGS)?;
    Ok(quote! { __e.arguments.push(#argument); })
}
fn metadata(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let name = name(input)?;
    comma(input, "metadata :name, :type")?;
    let type_ = type_ref(input)?;
    let entity = Entity::parse(head, input, &METADATA, STEP_SIBLINGS)?;
    let metadata = entity.build(quote! { ::ash::resource::Metadata::new(#name, #type_) });
    Ok(quote! { __e.metadata.push(#metadata); })
}
fn pagination(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let entity = Entity::parse_bare(head, input, &PAGINATION)?;
    let pagination = entity.build(quote! { ::ash::resource::Pagination::default() });
    Ok(quote! { __e.pagination = ::std::option::Option::Some(#pagination); })
}
macro_rules! manual {
    ($($function:ident: $variant:ident($helper:ident)),*) => {$(
        fn $function(input: ParseStream) -> Result<TokenStream> {
            let manual = implementation(input, quote! { ::ash::resource::manual::$helper })?;
            Ok(quote! { ::ash::resource::Manual::$variant(#manual) })
        }
    )*};
}
manual!(
    manual_create: Create(manual_create_fn),
    manual_read: Read(manual_read_fn),
    manual_update: Update(manual_update_fn),
    manual_destroy: Destroy(manual_destroy_fn)
);
fn action_implementation(input: ParseStream) -> Result<TokenStream> {
    let path = quote! { ::ash::resource::action_impl };
    if util::peek_call(input, "reactor") {
        let run = crate::reactor::run_reactor(input)?;
        return Ok(quote! { #path::IntoActionImpl::into_action_impl(#run) });
    }
    let rust = term::parse_implementation(input)?;
    Ok(match term::function(&rust) {
        Some((arity, _)) => {
            if arity.is_some_and(|arity| arity != 2) {
                let message = "expected a function of two arguments: the input and the context";
                return Err(Error::new(rust.span(), message));
            }
            quote_spanned! {at(rust.span())=> #path::action_fn(#rust) }
        }
        None => {
            let rust = crate::expr::strip_parens(rust);
            quote_spanned! {at(rust.span())=> #path::IntoActionImpl::into_action_impl(#rust) }
        }
    })
}
/// `defaults [:read, :destroy, create: :*, update: [:title]]`
fn defaults(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let term: Term = input.parse()?;
    let Term::List(items, _) = &term else {
        return Err(term.error("expected a list, as in `[:read, create: :*]`"));
    };
    if items.is_empty() {
        return Ok(quote! { __e.no_default_actions = true; });
    }
    let types = ["create", "read", "update", "destroy"];
    let statements = items
        .iter()
        .map(|item| {
            let (name, accept) = match item {
                Item::Pair(name, accept) => (name, Some(accept)),
                Item::Term(Term::Atom(name)) => (name, None),
                Item::Term(other) => {
                    return Err(other.error("expected `:read` or `create: [:field]`"));
                }
            };
            if !types.contains(&name.text.as_str()) {
                return Err(util::unknown("type of action", name, &types));
            }
            interface::declare_action(&name.text, &name.text, false);
            let variant = Ident::new(&util::capitalize(&name.text), name.span);
            let accept = match accept {
                Some(accept) => {
                    if matches!(name.text.as_str(), "read") {
                        return Err(Error::new(name.span, "read actions do not accept attributes"));
                    }
                    let accept = accept_term(accept)?;
                    quote! { ::std::option::Option::Some(#accept) }
                }
                None => quote! { ::std::option::Option::None },
            };
            Ok(quote! {
                __e.default_actions.push(::ash::resource::DefaultAction {
                    type_: ::ash::resource::ActionType::#variant,
                    accept: #accept,
                });
            })
        })
        .collect::<Result<TokenStream>>()?;
    Ok(statements)
}
fn action(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let kind = head.name.text.as_str();
    let (spec, variant) = match kind {
        "create" => (&CREATE, "Create"),
        "read" => (&READ, "Read"),
        "update" => (&UPDATE, "Update"),
        "destroy" => (&DESTROY, "Destroy"),
        _ => (&ACTION, "Action"),
    };
    let term: Term = input.parse()?;
    let name = term.name()?;
    let mut returns = None;
    if kind == "action" && has_argument(input) {
        input.parse::<Token![,]>()?;
        returns = Some(type_ref(input)?);
    }
    let mut entity = Entity::parse(head, input, spec, &ACTIONS.names())?;
    entity.push(head.locate(input));
    if let Term::Atom(name) = &term {
        let get = entity.has("get_by")
            || entity.take("get?").is_some_and(|value| value.to_string() == "true");
        interface::declare_action(&name.text, kind, get);
    }
    if let Some(returns) = returns {
        entity.push(quote! { __e.returns = ::std::option::Option::Some(#returns); });
    }
    let variant = Ident::new(variant, head.span());
    let action = entity.build(quote! {
        ::ash::resource::Action::new(::ash::resource::ActionType::#variant, #name)
    });
    // In a function of its own, because definitions of actions can be long
    Ok(quote! {
        __e.actions.push({
            fn __action() -> ::ash::resource::Action { #action }
            __action()
        });
    })
}

// ------------------------------------------------------------------ Global steps, pipelines

pub static CHANGES: Spec =
    Spec { label: "changes", options: &[], nested: &[("change", global_change)] };
pub static PREPARATIONS: Spec =
    Spec { label: "preparations", options: &[], nested: &[("prepare", global_prepare)] };
pub static VALIDATIONS: Spec =
    Spec { label: "validations", options: &[], nested: &[("validate", global_validate)] };
static PIPELINE: Spec = Spec {
    label: "pipeline",
    options: &[&[some("description", "description", string)]],
    nested: &[
        ("change", action_change),
        ("validate", action_validate),
        ("prepare", action_prepare),
    ],
};
pub static PIPELINES: Spec =
    Spec { label: "pipelines", options: &[], nested: &[("pipeline", pipeline)] };

fn global_change(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let change = change_def(head, input, &GLOBAL_CHANGE)?;
    Ok(quote! { __e.changes.push(#change); })
}
fn global_prepare(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let preparation = preparation_def(head, input, Kind::Preparation)?;
    Ok(quote! { __e.preparations.push(#preparation); })
}
fn global_validate(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let validation = validation_def(head, input, &GLOBAL_VALIDATE)?;
    Ok(quote! { __e.validations.push(#validation); })
}
fn pipeline(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let name = name(input)?;
    let entity = Entity::parse(head, input, &PIPELINE, &PIPELINES.names())?;
    let pipeline = entity.build(quote! {
        ::ash::resource::Pipeline {
            name: #name,
            description: ::std::option::Option::None,
            steps: ::std::vec![],
        }
    });
    Ok(quote! { __e.pipelines.push(#pipeline); })
}
