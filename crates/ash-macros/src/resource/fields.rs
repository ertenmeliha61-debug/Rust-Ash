//! The sections of a resource that define its fields.

use crate::convert::*;
use crate::entity::{self, Entity, Head, Nested, Opt, Spec, comma, has_argument, set, some, taken};
use crate::interface;
use crate::term::{self, Item, Scope, Term};
use crate::util;
use crate::util::at;
use proc_macro2::{Group, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Error, Ident, Result, Token, token};

// ---------------------------------------------------------------------------------- Attributes

static ATTRIBUTE_OPTIONS: &[Opt] = &[
    set("labels", "labels", labels),
    set("constraints", "constraints", constraints),
    some("description", "description", string),
    set("sensitive?", "sensitive", boolean),
    set("source", "source", name),
    set("select_by_default?", "select_by_default", boolean),
    set("always_select?", "always_select", boolean),
    set("primary_key?", "primary_key", boolean),
    set("allow_nil?", "allow_nil", boolean),
    set("generated?", "generated", boolean),
    set("writable?", "writable", boolean),
    set("public?", "public", boolean),
    some("default", "default", default_value),
    some("update_default", "update_default", default_value),
    set("filterable?", "filterable", filterable),
    set("sortable?", "sortable", boolean),
    set("match_other_defaults?", "match_other_defaults", boolean),
];
static ATTRIBUTE: Spec = Spec { label: "attribute", options: &[ATTRIBUTE_OPTIONS], nested: &[] };
/// The shortcuts also accept another type.
static TYPED_ATTRIBUTE: Spec = Spec {
    label: "attribute",
    options: &[ATTRIBUTE_OPTIONS, &[set("type", "type_", type_ref)]],
    nested: &[],
};
pub static ATTRIBUTES: Spec = Spec {
    label: "attributes",
    options: &[],
    nested: &[
        ("attribute", attribute),
        ("create_timestamp", attribute_shortcut),
        ("update_timestamp", attribute_shortcut),
        ("integer_primary_key", attribute_shortcut),
        ("uuid_primary_key", attribute_shortcut),
        ("uuid_v7_primary_key", attribute_shortcut),
        ("timestamps", timestamps),
    ],
};
fn attribute(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let name = name(input)?;
    comma(input, "attribute :name, :type")?;
    let type_ = type_ref(input)?;
    let entity = Entity::parse(head, input, &ATTRIBUTE, &ATTRIBUTES.names())?;
    let attribute = entity.build(quote! { ::ash::resource::Attribute::new(#name, #type_) });
    Ok(quote! { __e.attributes.push(#attribute); })
}
fn attribute_shortcut(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let name = name(input)?;
    let entity = Entity::parse(head, input, &TYPED_ATTRIBUTE, &ATTRIBUTES.names())?;
    let constructor = Ident::new(&head.name.text, head.span());
    let attribute = entity.build(quote! { ::ash::resource::Attribute::#constructor(#name) });
    Ok(quote! { __e.attributes.push(#attribute); })
}
/// `timestamps()`, or `timestamps public?: true` for both attributes.
fn timestamps(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let entity = if input.peek(token::Paren) {
        let group: Group = input.parse()?;
        let mut entity = Entity::default();
        entity::parse_group(&group, |input| {
            entity = Entity::parse_bare(head, input, &TYPED_ATTRIBUTE)?;
            Ok(())
        });
        entity
    } else {
        Entity::parse_bare(head, input, &TYPED_ATTRIBUTE)?
    };
    let inserted =
        entity.build(quote! { ::ash::resource::Attribute::create_timestamp("inserted_at") });
    let updated =
        entity.build(quote! { ::ash::resource::Attribute::update_timestamp("updated_at") });
    Ok(quote! {
        __e.attributes.push(#inserted);
        __e.attributes.push(#updated);
    })
}

// ------------------------------------------------------------------------------- Relationships

static RELATIONSHIP_OPTIONS: &[Opt] = &[
    set("labels", "labels", labels),
    some("description", "description", string),
    some("destination_attribute", "destination_attribute", name),
    set("validate_destination_attribute?", "validate_destination_attribute", boolean),
    some("source_attribute", "source_attribute", name),
    set("relationship_context", "context", map),
    set("public?", "public", boolean),
    some("not_found_message", "not_found_message", string),
    set("writable?", "writable", boolean),
    some("read_action", "read_action", name),
    set("read_action_arguments", "read_action_arguments", map),
    some("domain", "domain", domain),
    set("filterable?", "filterable", boolean),
    set("sortable?", "sortable", boolean),
    some("sort", "sort", sort),
    some("default_sort", "default_sort", sort),
    set("could_be_related_at_creation?", "could_be_related_at_creation", boolean),
    some("violation_message", "violation_message", string),
    set("authorize_read_with", "authorize_read_with", authorize_with),
    set("allow_forbidden_field?", "allow_forbidden_field", boolean),
    some("temporal_keys", "temporal_keys", temporal_keys),
];
static LOADED_OPTIONS: &[Opt] = &[
    some("manual", "manual", manual_relationship),
    set("no_attributes?", "no_attributes", boolean),
    some("through", "through_path", names),
    some("offset", "offset", integer),
];
static HAS_ONE: Spec = Spec {
    label: "has_one",
    options: &[
        RELATIONSHIP_OPTIONS,
        LOADED_OPTIONS,
        &[set("allow_nil?", "allow_nil", boolean), set("from_many?", "from_many", boolean)],
    ],
    nested: &[("filter", filter)],
};
static HAS_MANY: Spec = Spec {
    label: "has_many",
    options: &[RELATIONSHIP_OPTIONS, LOADED_OPTIONS, &[some("limit", "limit", integer)]],
    nested: &[("filter", filter)],
};
static BELONGS_TO: Spec = Spec {
    label: "belongs_to",
    options: &[
        RELATIONSHIP_OPTIONS,
        &[
            set("primary_key?", "primary_key", boolean),
            set("allow_nil?", "allow_nil", boolean),
            some("attribute_writable?", "attribute_writable", boolean),
            some("attribute_public?", "attribute_public", boolean),
            set("attribute_always_select?", "attribute_always_select", boolean),
            set("define_attribute?", "define_attribute", boolean),
            set("attribute_type", "attribute_type", type_ref),
        ],
    ],
    nested: &[("filter", filter)],
};
static MANY_TO_MANY: Spec = Spec {
    label: "many_to_many",
    options: &[
        RELATIONSHIP_OPTIONS,
        &[
            some("through", "through", resource),
            some("join_relationship", "join_relationship", name),
            some("source_attribute_on_join_resource", "source_attribute_on_join_resource", name),
            some(
                "destination_attribute_on_join_resource",
                "destination_attribute_on_join_resource",
                name,
            ),
        ],
    ],
    nested: &[("filter", filter)],
};
pub static RELATIONSHIPS: Spec = Spec {
    label: "relationships",
    options: &[],
    nested: &[
        ("has_one", relationship),
        ("has_many", relationship),
        ("many_to_many", relationship),
        ("belongs_to", relationship),
    ],
};
fn relationship(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let (spec, type_) = match head.name.text.as_str() {
        "has_one" => (&HAS_ONE, quote! { HasOne }),
        "has_many" => (&HAS_MANY, quote! { HasMany }),
        "belongs_to" => (&BELONGS_TO, quote! { BelongsTo }),
        _ => (&MANY_TO_MANY, quote! { ManyToMany }),
    };
    let name = name(input)?;
    let destination = if has_argument(input) {
        input.parse::<Token![,]>()?;
        let destination = resource(input)?;
        quote! { ::std::option::Option::Some(#destination) }
    } else if spec.names().contains(&"offset") && !input.is_empty() {
        // `has_many :tags, through: [:post_tags, :tag]`
        quote! { ::std::option::Option::None }
    } else {
        return Err(input.error(format!(
            "expected `, Destination`, as in `{} :name, Destination`",
            head.name.text
        )));
    };
    let entity = Entity::parse(head, input, spec, &RELATIONSHIPS.names())?;
    let relationship = entity.build(quote! {
        ::ash::resource::Relationship::new(
            ::ash::resource::RelationshipType::#type_,
            #name,
            #destination,
        )
    });
    Ok(quote! { __e.relationships.push(#relationship); })
}
fn manual_relationship(input: ParseStream) -> Result<TokenStream> {
    implementation(input, quote! { ::ash::resource::manual::manual_relationship_fn })
}
/// `filter expr(..)`: several of them are combined.
pub fn filter(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let filter = filter_value(input)?;
    Ok(quote! {
        __e.filter = ::std::option::Option::Some(
            ::ash::__private::add_filter(__e.filter.take(), #filter),
        );
    })
}

// -------------------------------------------------------------------- Calculations, aggregates

static ARGUMENT_OPTIONS: &[Opt] = &[
    set("labels", "labels", labels),
    some("description", "description", string),
    set("constraints", "constraints", constraints),
    set("allow_nil?", "allow_nil", boolean),
    set("public?", "public", boolean),
    set("sensitive?", "sensitive", boolean),
    some("default", "default", default_value),
];
pub static ARGUMENT: Spec = Spec { label: "argument", options: &[ARGUMENT_OPTIONS], nested: &[] };
static CALCULATION_ARGUMENT: Spec = Spec {
    label: "argument",
    options: &[ARGUMENT_OPTIONS, &[set("allow_expr?", "allow_expr", boolean)]],
    nested: &[],
};
static CALCULATE: Spec = Spec {
    label: "calculate",
    options: &[&[
        taken("calculation", calculation),
        set("async?", "async_", boolean),
        set("constraints", "constraints", constraints),
        set("labels", "labels", labels),
        some("description", "description", string),
        set("public?", "public", boolean),
        set("sensitive?", "sensitive", boolean),
        set("authorize?", "authorize", boolean),
        set("load", "load", load),
        set("allow_nil?", "allow_nil", boolean),
        set("filterable?", "filterable", filterable),
        set("sortable?", "sortable", boolean),
        set("field?", "field", boolean),
        some("multitenancy", "multitenancy", multitenancy_mode),
    ]],
    nested: &[("argument", calculation_argument)],
};
pub static CALCULATIONS: Spec =
    Spec { label: "calculations", options: &[], nested: &[("calculate", calculate)] };

/// `:name, :type` and options, as an `Argument`.
pub fn argument_with(
    head: &Head,
    input: ParseStream,
    spec: &Spec,
    siblings: &[&str],
) -> Result<(TokenStream, Entity)> {
    let name = name(input)?;
    comma(input, "argument :name, :type")?;
    let type_ = type_ref(input)?;
    let entity = Entity::parse(head, input, spec, siblings)?;
    let constructor = quote! { ::ash::resource::Argument::new(#name, #type_) };
    Ok((entity.build(constructor), entity))
}
fn calculation_argument(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let (argument, _) = argument_with(head, input, &CALCULATION_ARGUMENT, &CALCULATE.names())?;
    Ok(quote! { __e.arguments.push(#argument); })
}
/// Something that implements `IntoCalculation`.
fn calculation(input: ParseStream) -> Result<TokenStream> {
    let builtins = quote! { ::ash::resource::calculation::builtins };
    if util::peek_call(input, "concat") {
        input.parse::<Ident>()?;
        let content;
        syn::parenthesized!(content in input);
        let keys = names(&content)?;
        let separator = if content.is_empty() {
            quote! { "" }
        } else {
            content.parse::<Token![,]>()?;
            let separator: syn::Expr = content.parse()?;
            quote! { #separator }
        };
        return Ok(quote! { #builtins::concat(#keys, #separator) });
    }
    let term = match input.peek(token::Brace) {
        true => Term::Rust(term::parse_implementation(input)?),
        false => input.parse::<Term>()?,
    };
    match term {
        Term::Rust(rust) => Ok(match term::function(&rust) {
            Some((arity, _)) => {
                if arity.is_some_and(|arity| arity != 2) {
                    return Err(Error::new(
                        rust.span(),
                        "expected a function of two arguments: the records and the context",
                    ));
                }
                quote_spanned! {at(rust.span())=> ::ash::resource::calculation::calculation_fn(#rust) }
            }
            None => {
                let rust = crate::expr::strip_parens(rust);
                quote! { #rust }
            }
        }),
        Term::Atom(name) => {
            Err(Error::new(name.span, "expected a calculation: `expr(..)`, a struct or a function"))
        }
        // `expr(..)`, or a constant
        term => {
            let expr = term.expr_in(Scope::Definition);
            Ok(quote! { #builtins::Expression { expr: #expr } })
        }
    }
}
fn calculate(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let usage = "calculate :name, :type, expr(..)";
    let name = name(input)?;
    comma(input, usage)?;
    let type_ = type_ref(input)?;
    let argument = if has_argument(input) {
        input.parse::<Token![,]>()?;
        Some(calculation(input)?)
    } else {
        None
    };
    let mut entity = Entity::parse(head, input, &CALCULATE, &CALCULATIONS.names())?;
    entity.push(head.locate(input));
    let calculation = argument
        .as_ref()
        .or(entity.take("calculation"))
        .ok_or_else(|| Error::new(head.span(), format!("a calculation is required: `{usage}`")))?;
    let calculation = entity.build(quote! {
        ::ash::resource::CalculationDef::new(#name, #type_, #calculation)
    });
    Ok(quote! { __e.calculations.push(#calculation); })
}

static AGGREGATE_OPTIONS: &[Opt] = &[
    set("labels", "labels", labels),
    some("read_action", "read_action", name),
    some("description", "description", string),
    some("default", "default", default_value),
    some("filter", "filter", filter_value),
    set("public?", "public", boolean),
    set("filterable?", "filterable", filterable),
    set("sortable?", "sortable", boolean),
    set("sensitive?", "sensitive", boolean),
    set("authorize?", "authorize", boolean),
    some("multitenancy", "multitenancy", multitenancy_mode),
];
static AGGREGATE_NESTED: &[Nested] = &[("join_filter", join_filter)];
const FIELD: Opt = some("field", "field", name);
const SORT: Opt = some("sort", "sort", sort);
const UNIQ: Opt = set("uniq?", "uniq", boolean);
const INCLUDE_NIL: Opt = set("include_nil?", "include_nil", boolean);
macro_rules! aggregate_spec {
    ($name:ident, $label:literal, [$($option:expr),*]) => {
        static $name: Spec = Spec {
            label: $label,
            options: &[AGGREGATE_OPTIONS, &[$($option),*]],
            nested: AGGREGATE_NESTED,
        };
    };
}
aggregate_spec!(COUNT, "count", [UNIQ, FIELD]);
aggregate_spec!(EXISTS, "exists", []);
aggregate_spec!(FIRST, "first", [INCLUDE_NIL, SORT, FIELD]);
aggregate_spec!(LIST, "list", [INCLUDE_NIL, UNIQ, SORT, FIELD]);
aggregate_spec!(SUM, "sum", [FIELD]);
aggregate_spec!(MAX, "max", [FIELD]);
aggregate_spec!(MIN, "min", [FIELD]);
aggregate_spec!(AVG, "avg", [FIELD]);
aggregate_spec!(
    CUSTOM,
    "custom",
    [
        FIELD,
        SORT,
        some("implementation", "implementation", custom_aggregate),
        set("constraints", "constraints", constraints)
    ]
);
pub static AGGREGATES: Spec = Spec {
    label: "aggregates",
    options: &[],
    nested: &[
        ("count", aggregate),
        ("exists", aggregate),
        ("first", aggregate),
        ("sum", aggregate),
        ("list", aggregate),
        ("max", aggregate),
        ("min", aggregate),
        ("avg", aggregate),
        ("custom", aggregate),
    ],
};
fn custom_aggregate(input: ParseStream) -> Result<TokenStream> {
    let rust = crate::expr::strip_parens(term::parse_implementation(input)?);
    Ok(quote_spanned! {at(rust.span())=> ::std::sync::Arc::new(#rust) })
}
fn join_filter(_: &Head, input: ParseStream) -> Result<TokenStream> {
    let path = names(input)?;
    comma(input, "join_filter :relationship, expr(..)")?;
    let filter = filter_value(input)?;
    Ok(quote! { __e.join_filters.push((#path, #filter)); })
}
fn aggregate(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let kind = head.name.text.as_str();
    let (spec, variant) = match kind {
        "count" => (&COUNT, "Count"),
        "exists" => (&EXISTS, "Exists"),
        "first" => (&FIRST, "First"),
        "sum" => (&SUM, "Sum"),
        "list" => (&LIST, "List"),
        "max" => (&MAX, "Max"),
        "min" => (&MIN, "Min"),
        "avg" => (&AVG, "Avg"),
        _ => (&CUSTOM, "Custom"),
    };
    let usage = match kind {
        "count" | "exists" => format!("{kind} :name, :relationship"),
        "custom" => "custom :name, :relationship, :type".to_owned(),
        _ => format!("{kind} :name, :relationship, :field"),
    };
    let name = name(input)?;
    comma(input, &usage)?;
    // A path of relationships, or a resource
    let target = quote! { ::ash::resource::AggregateTarget };
    let target = if input.peek(Token![:]) || input.peek(token::Bracket) {
        let path = names(input)?;
        quote! { #target::Relationship(#path) }
    } else {
        let resource = resource(input)?;
        quote! { #target::Resource(#resource) }
    };
    let variant = Ident::new(variant, head.span());
    let mut constructor_kind = quote! { ::ash::resource::AggregateKind::#variant };
    let mut field = None;
    if kind == "custom" {
        comma(input, &usage)?;
        let type_ = type_ref(input)?;
        constructor_kind.extend(quote! { (#type_) });
    } else if !matches!(kind, "count" | "exists") && has_argument(input) {
        input.parse::<Token![,]>()?;
        field = Some(crate::convert::name(input)?);
    }
    let mut entity = Entity::parse(head, input, spec, &AGGREGATES.names())?;
    match field {
        Some(field) => entity.push(quote! { __e.field = ::std::option::Option::Some(#field); }),
        None if !matches!(kind, "count" | "exists" | "custom") && !entity.has("field") => {
            return Err(Error::new(head.span(), format!("a field is required: `{usage}`")));
        }
        None => {}
    }
    let aggregate = entity.build(quote! {
        ::ash::resource::AggregateDef::new(#name, #constructor_kind, #target)
    });
    Ok(quote! { __e.aggregates.push(#aggregate); })
}

// ---------------------------------------------------------------------------------- Identities

static IDENTITY: Spec = Spec {
    label: "identity",
    options: &[&[
        some("where", "where_", filter_value),
        set("nils_distinct?", "nils_distinct", boolean),
        set("eager_check?", "eager_check", boolean),
        some("eager_check_with", "eager_check_with", domain),
        set("pre_check?", "pre_check", boolean),
        some("pre_check_with", "pre_check_with", domain),
        some("description", "description", string),
        some("field_names", "field_names", names),
        some("message", "message", string),
        set("all_tenants?", "all_tenants", boolean),
    ]],
    nested: &[],
};
pub static IDENTITIES: Spec =
    Spec { label: "identities", options: &[], nested: &[("identity", identity)] };
fn identity(head: &Head, input: ParseStream) -> Result<TokenStream> {
    let term: Term = input.parse()?;
    let name = term.name()?;
    comma(input, "identity :name, [:field]")?;
    let keys: Term = input.parse()?;
    if let Term::Atom(name) = &term {
        let key = |term: &Term| match term {
            Term::Atom(name) => Some(name.text.clone()),
            _ => None,
        };
        let keys = match &keys {
            Term::List(items, _) => items
                .iter()
                .filter_map(|item| if let Item::Term(term) = item { key(term) } else { None })
                .collect(),
            term => key(term).into_iter().collect(),
        };
        interface::declare_identity(&name.text, keys);
    }
    let keys = keys.names()?;
    let mut entity = Entity::parse(head, input, &IDENTITY, &IDENTITIES.names())?;
    entity.push(quote! { __e.keys = #keys; });
    let identity = entity.build(quote! { ::ash::resource::Identity::new(#name, &[]) });
    Ok(quote! { __e.identities.push(#identity); })
}
