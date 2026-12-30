//! Everything that introspection says about a definition, as the JSON document that
//! `tools/differential/definitions/dump.ex` makes of the original.

use ash::domain::{AuthorizeWhen, Domain, ResourceReference};
use ash::expr::{BoolOp, Expr, Template};
use ash::load::{LoadItem, LoadStatement};
use ash::manifest::{Manifest, ManifestOpts, Visibility};
use ash::notifier::pub_sub::{
    BroadcastType, Publication, PublicationTransform, PublishOn, TopicPart, publications,
};
use ash::page::PageType;
use ash::policy::{
    self, AccessType, CheckRef, FieldPolicy, FieldSelection, PolicyCheck, PrivateFields,
};
use ash::resource::validation::Validation;
use ash::resource::*;
use ash::sort::{SortField, SortInput};
use ash::{Atom, Keyword, Map, Resource, TypeRef, Value};
use serde_json::{Value as Json, json};
use std::sync::Arc;

// ---------------------------------------------------------------------------------------- Values

pub fn atom(name: Atom) -> Json {
    match name.as_str() {
        "nil" => Json::Null,
        "true" => true.into(),
        "false" => false.into(),
        text if text.starts_with(|c: char| c.is_ascii_uppercase()) => text.into(),
        _ => format!("{name:?}").into(),
    }
}
fn option<T>(value: Option<T>, dump: impl FnOnce(T) -> Json) -> Json {
    value.map_or(Json::Null, dump)
}
fn list<T>(items: impl IntoIterator<Item = T>, dump: impl FnMut(T) -> Json) -> Json {
    Json::Array(items.into_iter().map(dump).collect())
}
fn type_(type_: &TypeRef) -> Json {
    match type_.array_inner() {
        Some(inner) => json!({"tuple": [":array", self::type_(inner)]}),
        None => type_.name().to_string().into(),
    }
}
/// Sorted, except for the names of fields and members of unions, and without what arrays have by
/// default, which the original does not show.
fn constraints(constraints: &Keyword) -> Json {
    let is_array_default = |name: &str, value: &Value| match name {
        "nil_items?" | "remove_nil_items?" => *value == Value::Bool(false),
        "empty_values" => *value == Value::list([""]),
        _ => false,
    };
    let is_array = constraints.has_key("items");
    let mut pairs: Vec<Json> = (constraints.iter())
        .filter(|(name, value)| !is_array || !is_array_default(name, value))
        .map(|(name, value)| {
            let value = match (name.as_str(), value) {
                ("fields" | "types", Value::Keyword(fields)) if !fields.is_empty() => {
                    json!({"keyword": list(fields.iter(), |(name, options)| match options {
                        Value::Keyword(options) => json!([name.as_str(), self::constraints(options)]),
                        other => json!([name.as_str(), term(other)]),
                    })})
                }
                ("items" | "constraints", Value::Keyword(nested)) => self::constraints(nested),
                (_, value) => term(value),
            };
            json!([name.as_str(), value])
        })
        .collect();
    if pairs.is_empty() {
        return json!([]);
    }
    pairs.sort_by_key(|pair| pair[0].to_string());
    json!({"keyword": pairs})
}
/// Any value, with its type.
pub fn term(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => (*value).into(),
        Value::Int(value) => {
            i64::try_from(*value).map_or_else(|_| value.to_string().into(), Json::from)
        }
        Value::Float(_) => format!("float {value:?}").into(),
        Value::Decimal(_) => format!("decimal {value}").into(),
        Value::Atom(name) => atom(*name),
        Value::Str(text) => format!("\"{text}\"").into(),
        Value::CiString(_) => format!("ci {value}").into(),
        Value::Date(_) => format!("Date {value}").into(),
        Value::Time(_) => format!("Time {value}").into(),
        Value::NaiveDateTime(_) => format!("NaiveDateTime {value}").into(),
        Value::DateTime(_) => format!("DateTime {value}").into(),
        Value::Regex(regex) => format!("regex {}", regex.0).into(),
        Value::Function(function) => self::function(&function.name, function.arity),
        Value::Type(type_) => self::type_(type_),
        Value::Resource(resource) => resource.name().to_string().into(),
        Value::Domain(domain) => domain.name().to_string().into(),
        Value::Tuple(items) => json!({"tuple": list(items.iter(), term)}),
        Value::List(items) => {
            let pairs: Option<Vec<Json>> = (items.iter())
                .map(|item| match item {
                    Value::Tuple(pair) => match &pair[..] {
                        [Value::Atom(name), value] => Some(json!([name.as_str(), term(value)])),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            match pairs {
                Some(pairs) if !pairs.is_empty() => json!({"keyword": pairs}),
                _ => list(items.iter(), term),
            }
        }
        Value::Keyword(keyword) => self::keyword(keyword),
        Value::Map(map) => self::map(map),
        Value::Expr(expr) => json!({"expr": expression(expr)}),
        Value::Opaque(opaque) if opaque.downcast_ref::<ash::DomainRef>().is_some() => {
            option(opaque.downcast_ref::<ash::DomainRef>(), |d| d.get().name().to_string().into())
        }
        other => format!("{other:?}").into(),
    }
}
fn function(name: &str, arity: usize) -> Json {
    if name.contains(':') { format!("function/{arity}") } else { format!("&{name}/{arity}") }.into()
}
fn keyword(keyword: &Keyword) -> Json {
    if keyword.is_empty() {
        return json!([]);
    }
    json!({"keyword": list(keyword, |(name, value)| match name.as_str() {
        "expr" => json!(["expr", {"expr": expression(&Expr::value(value.clone()))}]),
        name => json!([name, term(value)]),
    })})
}
fn map(map: &Map) -> Json {
    let mut pairs: Vec<Json> =
        map.iter().map(|(key, value)| json!([term(key), term(value)])).collect();
    pairs.sort_by_key(|pair| pair.to_string());
    json!({"map": pairs})
}
fn names<'a>(names: impl IntoIterator<Item = &'a Atom>) -> Json {
    list(names, |name| name.as_str().into())
}
fn atoms<'a>(names: impl IntoIterator<Item = &'a Atom>) -> Json {
    list(names, |name| atom(*name))
}
fn sorted(names: impl IntoIterator<Item = Atom>) -> Json {
    let mut names: Vec<String> = names.into_iter().map(|name| name.to_string()).collect();
    names.sort();
    names.into()
}
fn default(value: &Option<DefaultValue>) -> Json {
    match value {
        None => Json::Null,
        Some(DefaultValue::Value(value)) => term(value),
        Some(DefaultValue::Lazy(lazy)) => function(&lazy.name, 0),
    }
}
fn filterable(value: Filterable) -> Json {
    match value {
        Filterable::Yes => true.into(),
        Filterable::No => false.into(),
        Filterable::SimpleEquality => ":simple_equality".into(),
    }
}
fn multitenancy(mode: MultitenancyMode) -> Json {
    match mode {
        MultitenancyMode::Enforce => ":enforce",
        MultitenancyMode::AllowGlobal => ":allow_global",
        MultitenancyMode::Bypass => ":bypass",
        MultitenancyMode::BypassAll => ":bypass_all",
    }
    .into()
}
fn accept(accept: &Option<Accept>) -> Json {
    match accept {
        None => Json::Null,
        Some(Accept::All) => ":*".into(),
        Some(Accept::Names(names)) => atoms(names),
    }
}
fn expr(expr: &Option<ash::Expr>) -> Json {
    option(expr.as_ref(), expression)
}
/// An expression as nested lists.
pub fn expression(expr: &Expr) -> Json {
    let all = |items: &[Expr]| list(items, expression);
    let tagged = |tag: &str, items: Vec<Json>| {
        Json::Array([Json::from(tag)].into_iter().chain(items).collect())
    };
    match expr {
        Expr::Value(Value::Expr(expr)) => expression(expr),
        Expr::Value(value) => match value {
            Value::List(items) if !items.is_empty() => {
                expression(&Expr::List(items.iter().cloned().map(Expr::value).collect()))
            }
            Value::Keyword(keyword) if !keyword.is_empty() => {
                let pairs = keyword.iter().map(|(name, value)| {
                    json!([name.as_str(), expression(&Expr::value(value.clone()))])
                });
                tagged("keyword", pairs.collect())
            }
            Value::Map(map) => expression(&Expr::Map(
                map.iter().map(|(k, v)| (Expr::value(k.clone()), Expr::value(v.clone()))).collect(),
            )),
            value => term(value),
        },
        Expr::Ref(r) => json!(["ref", names(&r.relationship_path), r.name().as_str()]),
        Expr::Call(call) => {
            let mut args: Vec<Json> = call.args.iter().map(expression).collect();
            if let Some(named) = &call.named {
                let pairs = named.iter().map(|(name, e)| json!([name.as_str(), expression(e)]));
                args.push(tagged("keyword", pairs.collect()));
            }
            json!(["call", call.name.as_str(), args, names(&call.relationship_path)])
        }
        Expr::Bool(op, left, right) => {
            let op = if *op == BoolOp::And { "and" } else { "or" };
            json!([op, expression(left), expression(right)])
        }
        Expr::Not(expr) => json!(["not", expression(expr)]),
        Expr::Parent(expr) => json!(["parent", expression(expr)]),
        Expr::UpsertConflict(field) => {
            json!(["upsert_conflict", ["ref", [], field.name().as_str()]])
        }
        Expr::Exists(e) => json!([
            "exists",
            names(&e.path),
            expression(&e.expr),
            names(&e.at_path),
            e.resource.map(|r| r.get().name().to_string()),
        ]),
        Expr::List(items) => {
            let items = items.iter().map(expression).collect();
            tagged("list", items)
        }
        Expr::Tuple(items) => json!({"tuple": all(items)}),
        Expr::Map(items) => {
            let mut items: Vec<Json> =
                items.iter().map(|(k, v)| json!([expression(k), expression(v)])).collect();
            items.sort_by_key(|item| item.to_string());
            tagged("map", items)
        }
        Expr::Template(template) => match template {
            Template::Tenant => json!(["tenant"]),
            Template::Arg(name) => json!(["arg", name.as_str()]),
            Template::Actor(path) => json!(["actor", list(path, term)]),
            Template::Context(path) => json!(["context", list(path, term)]),
            Template::AtomicRef(name) => json!(["atomic_ref", name.as_str()]),
            Template::Ref { path, name } => json!(["template_ref", all(path), expression(name)]),
            Template::Combinations(name) => json!(["combinations", name.as_str()]),
            Template::Previous(name) => json!(["previous", name.as_str()]),
        },
        Expr::Function(function) if function.func.name() == "get_path" => {
            let args: Vec<Json> = function.args.iter().map(expression).collect();
            json!(["call", "get_path", args, []])
        }
        Expr::Op(_) | Expr::Function(_) | Expr::Custom(_) => format!("{expr:?}").into(),
    }
}
fn implementation(name: Atom, opts: &Keyword) -> Json {
    let mut opts = opts.clone();
    opts.0.retain(|(name, value)| !value.is_nil() && *name != "func");
    opts.0.sort_by_key(|(name, _)| name.to_string());
    for (name, value) in &mut opts.0 {
        // How regular expressions are written differs
        if *name == "message" && value.to_string().starts_with("must match ") {
            *value = "must match".into();
        }
    }
    // Validations that consist of others
    let nested = |value: &Value| match value {
        Value::Tuple(pair) => match &pair[..] {
            [Value::Atom(name), Value::Keyword(opts)] => implementation(*name, opts),
            [Value::Atom(name), _] => implementation(*name, &Keyword::new()),
            _ => term(value),
        },
        _ => term(value),
    };
    let pairs = opts.iter().map(|(name, value)| match (name.as_str(), value) {
        ("validation", value) => json!(["validation", nested(value)]),
        ("validations", Value::List(items)) => json!(["validations", list(items.iter(), nested)]),
        ("expr", value) => json!(["expr", {"expr": expression(&Expr::value(value.clone()))}]),
        (name, value) => json!([name, term(value)]),
    });
    let pairs: Vec<Json> = pairs.collect();
    json!([name.as_str(), if pairs.is_empty() { json!([]) } else { json!({"keyword": pairs}) }])
}
fn validations(validations: &[Arc<dyn Validation>]) -> Json {
    list(validations, |v| implementation(v.name(), &v.opts()))
}
fn sort(sort: &Option<SortInput>) -> Json {
    let Some(sort) = sort else { return Json::Null };
    let item = |item: &ash::sort::SortInputItem| {
        let order = format!(":{}", item.order.as_str());
        match &item.field {
            SortField::Name { path, name, args } => {
                let name =
                    path.iter().map(|p| p.as_str()).chain([name.as_str()]).collect::<Vec<_>>();
                let order = match args {
                    None => json!(order),
                    Some(args) => json!({"tuple": [self::map(args), order]}),
                };
                json!([name.join("."), order])
            }
            other => json!([format!("{other:?}"), order]),
        }
    };
    json!({"keyword": list(&sort.0, item)})
}
fn load(load: &LoadStatement) -> Json {
    list(load.iter(), |item| match item {
        LoadItem::Field { name, nested, .. } if !nested.is_empty() => {
            json!([atom(*name), self::load(nested)])
        }
        LoadItem::Field { name, args: Some(args), .. } => {
            json!([atom(*name), [term(&args.clone().into())]])
        }
        item => option(item.name(), atom),
    })
}

// -------------------------------------------------------------------------------------- Entities

fn attribute(a: &Attribute) -> Json {
    json!({
        "entity": "Ash.Resource.Attribute",
        "name": atom(a.name),
        "type": type_(&a.type_),
        "constraints": constraints(&a.constraints),
        "allow_nil?": a.allow_nil,
        "generated?": a.generated,
        "primary_key?": a.primary_key,
        "public?": a.public,
        "writable?": a.writable,
        "always_select?": a.always_select,
        "select_by_default?": a.select_by_default,
        "default": default(&a.default),
        "update_default": default(&a.update_default),
        "description": quoted(&a.description),
        "source": atom(a.source),
        "match_other_defaults?": a.match_other_defaults,
        "sensitive?": a.sensitive,
        "filterable?": filterable(a.filterable),
        "sortable?": a.sortable,
    })
}
fn quoted(text: &Option<String>) -> Json {
    option(text.as_ref(), |text| format!("\"{text}\"").into())
}
fn relationship(r: &Relationship) -> Json {
    let entity = match r.type_ {
        RelationshipType::HasOne => "HasOne",
        RelationshipType::HasMany => "HasMany",
        RelationshipType::BelongsTo => "BelongsTo",
        RelationshipType::ManyToMany => "ManyToMany",
    };
    let mut json = json!({
        "entity": format!("Ash.Resource.Relationships.{entity}"),
        "name": atom(r.name),
        "type": format!(":{}", r.type_.as_str()),
        "cardinality": if r.is_many() { ":many" } else { ":one" },
        "source": r.source.as_str(),
        "destination": option(r.try_destination(), |d| d.name().to_string().into()),
        "destination_attribute": option(r.destination_attribute, atom),
        "source_attribute": option(r.source_attribute, atom),
        "validate_destination_attribute?": r.validate_destination_attribute,
        "public?": r.public,
        "description": quoted(&r.description),
        "context": map(&r.context),
        "not_found_message": quoted(&r.not_found_message),
        "violation_message": quoted(&r.violation_message),
        "read_action": option(r.read_action, atom),
        "read_action_arguments": map(&r.read_action_arguments),
        "domain": option(r.domain, |d| d.get().name().to_string().into()),
        "filterable?": r.filterable,
        "sortable?": r.sortable,
        "filter": expr(&r.filter),
        "sort": sort(&r.sort),
        "default_sort": sort(&r.default_sort),
        "authorize_read_with": match r.authorize_read_with {
            AuthorizeWith::Filter => ":filter",
            AuthorizeWith::Error => ":error",
        },
        "allow_forbidden_field?": r.allow_forbidden_field,
    });
    let object = json.as_object_mut().unwrap();
    let mut set = |name: &str, value: Json| _ = object.insert(name.into(), value);
    if r.type_ != RelationshipType::ManyToMany {
        set(
            "temporal_keys",
            option(r.temporal_keys, |(a, b)| json!({"tuple": [option(a, atom), option(b, atom)]})),
        );
        set("writable?", r.writable.into());
    }
    if r.type_ != RelationshipType::BelongsTo {
        set("could_be_related_at_creation?", r.could_be_related_at_creation.into());
    }
    match r.type_ {
        RelationshipType::HasOne | RelationshipType::HasMany => {
            set("no_attributes?", r.no_attributes.into());
            set("manual", option(r.manual.as_ref(), |m| m.name().to_string().into()));
            set("through", option(r.through_path.as_ref(), atoms));
            set("offset", r.offset.into());
            if r.type_ == RelationshipType::HasOne {
                set("from_many?", r.from_many.into());
                set("allow_nil?", r.allow_nil.into());
            } else {
                set("limit", r.limit.into());
                set(
                    "autogenerated_join_relationship_of",
                    option(r.autogenerated_join_relationship_of, atom),
                );
            }
        }
        RelationshipType::BelongsTo => {
            set("allow_nil?", r.allow_nil.into());
            set("primary_key?", r.primary_key.into());
            set("define_attribute?", r.define_attribute.into());
            set("attribute_type", type_(&r.attribute_type));
            set("attribute_writable?", r.attribute_writable.into());
            set("attribute_public?", r.attribute_public.into());
            set("attribute_always_select?", r.attribute_always_select.into());
        }
        RelationshipType::ManyToMany => {
            set("through", option(r.through, |t| t.get().name().to_string().into()));
            set("join_relationship", option(r.join_relationship, atom));
            set("source_attribute_on_join_resource", atom(r.source_attribute_on_join_resource()));
            set(
                "destination_attribute_on_join_resource",
                atom(r.destination_attribute_on_join_resource()),
            );
        }
    }
    json
}
fn argument(entity: &str, a: &Argument) -> Json {
    let mut json = json!({
        "entity": entity,
        "name": atom(a.name),
        "type": type_(&a.type_),
        "constraints": constraints(&a.constraints),
        "allow_nil?": a.allow_nil,
        "sensitive?": a.sensitive,
        "public?": a.public,
        "default": default(&a.default),
        "description": quoted(&a.description),
    });
    if entity.contains("Calculation") {
        let object = json.as_object_mut().unwrap();
        object.insert("allow_expr?".into(), a.allow_expr.into());
        // Accepted by the port, but unknown to the original
        object.retain(|name, _| !["description", "public?", "sensitive?"].contains(&name.as_str()));
    }
    json
}
fn calculation(c: &CalculationDef) -> Json {
    json!({
        "entity": "Ash.Resource.Calculation",
        "name": atom(c.name),
        "type": type_(&c.type_),
        "constraints": constraints(&c.constraints),
        "calculation": implementation(c.calculation.name(), &c.calculation.opts()),
        "arguments": list(&c.arguments, |a| argument("Ash.Resource.Calculation.Argument", a)),
        "description": quoted(&c.description),
        "allow_nil?": c.allow_nil,
        "field?": c.field,
        "filterable?": filterable(c.filterable),
        "sortable?": c.sortable,
        "sensitive?": c.sensitive,
        "authorize?": c.authorize,
        "multitenancy": option(c.multitenancy, multitenancy),
        "load": load(&c.load),
        "public?": c.public,
        "async?": c.async_,
    })
}
fn aggregate(a: &AggregateDef) -> Json {
    json!({
        "entity": "Ash.Resource.Aggregate",
        "name": atom(a.name),
        "kind": format!(":{}", a.kind.as_str()),
        "type": match &a.kind { AggregateKind::Custom(t) => type_(t), _ => Json::Null },
        "relationship_path": atoms(a.relationship_path()),
        "related?": a.related(),
        "resource": match &a.target {
            AggregateTarget::Resource(r) => r.get().name().to_string().into(),
            _ => Json::Null,
        },
        "field": option(a.field, atom),
        "filter": expr(&a.filter),
        "sort": sort(&a.sort),
        "read_action": option(a.read_action, atom),
        "default": default(&a.default),
        "description": quoted(&a.description),
        "public?": a.public,
        "uniq?": a.uniq,
        "include_nil?": a.include_nil,
        "implementation": option(a.implementation.as_ref(), |i| i.describe().into()),
        "constraints": constraints(&a.constraints),
        "join_filters": list(&a.join_filters, |(path, filter)| {
            json!([names(path), expression(filter)])
        }),
        "authorize?": a.authorize,
        "filterable?": filterable(a.filterable),
        "sortable?": a.sortable,
        "sensitive?": a.sensitive,
        "multitenancy": option(a.multitenancy, multitenancy),
    })
}
fn identity(i: &Identity) -> Json {
    json!({
        "entity": "Ash.Resource.Identity",
        "name": atom(i.name),
        "keys": atoms(&i.keys),
        "description": quoted(&i.description),
        "field_names": option(i.field_names.as_ref(), atoms),
        "message": quoted(&i.message),
        "eager_check?": i.eager_check,
        "eager_check_with": option(i.eager_check_with, |d| d.get().name().to_string().into()),
        "pre_check?": i.pre_check,
        "pre_check_with": option(i.pre_check_with, |d| d.get().name().to_string().into()),
        "where": expr(&i.where_),
        "nils_distinct?": i.nils_distinct,
        "all_tenants?": i.all_tenants,
    })
}
fn on(types: &[ActionType]) -> Json {
    list(types, |t| format!(":{}", t.as_str()).into())
}
/// A step of an action. `on` only exists for global ones.
fn step(step: &ActionStep) -> Json {
    let mut json = match step {
        ActionStep::Change(c) => change(c),
        ActionStep::Validation(v) => validation(v),
        ActionStep::Preparation(p) => preparation(p),
        ActionStep::PipeThrough(_) => "pipe_through".into(),
        ActionStep::Emit(e) => emit(e),
    };
    if let Some(on) = json.get_mut("on") {
        *on = Json::Null;
    }
    json
}
fn change(c: &ChangeDef) -> Json {
    json!({
        "entity": "Ash.Resource.Change",
        "change": implementation(c.change.name(), &c.change.opts()),
        "on": on(&c.on),
        "only_when_valid?": c.only_when_valid,
        "description": quoted(&c.description),
        "always_atomic?": c.always_atomic,
        "where": validations(&c.where_),
    })
}
fn validation(v: &ValidationDef) -> Json {
    json!({
        "entity": "Ash.Resource.Validation",
        "opts": implementation(v.validation.name(), &v.validation.opts()),
        "on": on(&v.on),
        "only_when_valid?": v.only_when_valid,
        "description": quoted(&v.description),
        "message": quoted(&v.message),
        "before_action?": v.before_action,
        "always_atomic?": v.always_atomic,
        "where": validations(&v.where_),
    })
}
fn preparation(p: &PreparationDef) -> Json {
    json!({
        "entity": "Ash.Resource.Preparation",
        "preparation": implementation(p.preparation.name(), &p.preparation.opts()),
        "on": on(&p.on),
        "only_when_valid?": p.only_when_valid,
        "where": validations(&p.where_),
    })
}
fn emit(e: &Emit) -> Json {
    json!({
        "entity": "Ash.Resource.Actions.Emit",
        "signal_module": e.signal_module.name().as_str(),
        "signal": atom(e.signal),
        "phase": format!(":{}", e.phase.as_str()),
        "fields": pairs(&e.fields),
        "values": list(&e.values, |(name, value)| json!([name.as_str(), expression(value)])),
        "where": validations(&e.where_),
        "dynamic?": e.dynamic,
        "description": quoted(&e.description),
    })
}
fn pairs(pairs: &[(Atom, Atom)]) -> Json {
    match pairs {
        [] => json!([]),
        pairs => json!({"keyword": list(pairs, |(a, b)| json!([a.as_str(), atom(*b)]))}),
    }
}
fn metadata(m: &Metadata) -> Json {
    json!({
        "entity": "Ash.Resource.Actions.Metadata",
        "name": atom(m.name),
        "type": type_(&m.type_),
        "constraints": constraints(&m.constraints),
        "allow_nil?": m.allow_nil,
        "default": default(&m.default),
        "description": quoted(&m.description),
    })
}
fn pagination(p: &Pagination) -> Json {
    json!({
        "entity": "Ash.Resource.Actions.Read.Pagination",
        "keyset?": p.keyset,
        "offset?": p.offset,
        "via_data_layer?": p.via_data_layer.map_or(":data_layer_default".into(), Json::from),
        "default_limit": p.default_limit,
        "countable": match p.countable {
            Countable::Yes => json!(true),
            Countable::No => json!(false),
            Countable::ByDefault => json!(":by_default"),
        },
        "max_page_size": p.max_page_size,
        "stable_sort": sort(&p.stable_sort),
        "required?": p.required,
        "paginate_by_default?": p.paginate_by_default,
    })
}
fn action(a: &Action) -> Json {
    let entity = match a.type_ {
        ActionType::Create => "Create",
        ActionType::Read => "Read",
        ActionType::Update => "Update",
        ActionType::Destroy => "Destroy",
        ActionType::Action => "Action",
    };
    let mut json = json!({
        "entity": format!("Ash.Resource.Actions.{entity}"),
        "name": atom(a.name),
        "type": format!(":{}", a.type_.as_str()),
        "primary?": a.primary,
        "description": quoted(&a.description),
        "transaction?": a.is_transactional(),
        "touches_resources": list(&a.touches_resources, |r| r.get().name().to_string().into()),
        "skip_unknown_inputs": accept(&Some(a.skip_unknown_inputs.clone())),
        "public?": a.public,
        "arguments": list(&a.arguments, |a| argument("Ash.Resource.Actions.Argument", a)),
        "skip_global_validations?": a.skip_global_validations,
    });
    let object = json.as_object_mut().unwrap();
    let mut set = |name: &str, value: Json| _ = object.insert(name.into(), value);
    let manual = match &a.manual {
        None => Json::Null,
        Some(Manual::Create(m)) => m.name().to_string().into(),
        Some(Manual::Read(m)) => m.name().to_string().into(),
        Some(Manual::Update(m)) => m.name().to_string().into(),
        Some(Manual::Destroy(m)) => m.name().to_string().into(),
    };
    let steps = list(&a.steps, step);
    let has_error_handler = a.error_handler.is_some();
    match a.type_ {
        ActionType::Read => {
            set("preparations", steps);
            set("manual", manual);
            set("metadata", list(&a.metadata, metadata));
            set("multitenancy", multitenancy(a.multitenancy));
            set("get?", a.get.into());
            set("get_by", atoms(&a.get_by));
            set("filter", expr(&a.filter));
            set("pagination", option(a.pagination.as_ref(), pagination));
            set("timeout", a.timeout.into());
            set("modify_query", a.modify_query.is_some().into());
            return json;
        }
        ActionType::Action => {
            set("preparations", steps);
            set("returns", option(a.returns.as_ref(), type_));
            set("constraints", constraints(&a.constraints));
            set("allow_nil?", a.allow_nil.into());
            set("run", option(a.run.as_ref(), |r| implementation(r.name(), &r.opts())));
        }
        _ => {
            set("changes", steps);
            set("manual", manual);
            set("metadata", list(&a.metadata, metadata));
            set("multitenancy", multitenancy(a.multitenancy));
            set("accept", accept(&a.accept));
            set("action_select", option(a.action_select.as_ref(), atoms));
            set("require_attributes", atoms(&a.require_attributes));
            set("allow_nil_input", atoms(&a.allow_nil_input));
            set("delay_global_validations?", a.delay_global_validations.into());
            set("notifiers", list(&a.notifiers, |n| n.name().to_string().into()));
        }
    }
    set("error_handler", has_error_handler.into());
    set("emits", list(&a.emits, emit));
    if a.type_ == ActionType::Create {
        set("upsert?", a.upsert.into());
        set("upsert_identity", option(a.upsert_identity, atom));
        set(
            "upsert_fields",
            match &a.upsert_fields {
                None => Json::Null,
                Some(UpsertFields::Fields(names)) => atoms(names),
                Some(UpsertFields::ReplaceAll) => ":replace_all".into(),
                Some(UpsertFields::Replace(names)) => json!({"tuple": [":replace", atoms(names)]}),
                Some(UpsertFields::ReplaceAllExcept(names)) => {
                    json!({"tuple": [":replace_all_except", atoms(names)]})
                }
            },
        );
        set("upsert_condition", expr(&a.upsert_condition));
        set("return_skipped_upsert?", a.return_skipped_upsert.into());
        set("allow_post_action_authorization?", a.allow_post_action_authorization.into());
    }
    if matches!(a.type_, ActionType::Update | ActionType::Destroy) {
        set("require_atomic?", a.require_atomic.into());
        set("atomic_upgrade?", a.atomic_upgrade.into());
        set("atomic_upgrade_with", option(a.atomic_upgrade_with, atom));
        set(
            "minimum_bulk_strategy",
            option(a.minimum_bulk_strategy, |s| {
                match s {
                    BulkStrategy::Atomic => ":atomic",
                    BulkStrategy::AtomicBatches => ":atomic_batches",
                    BulkStrategy::Stream => ":stream",
                }
                .into()
            }),
        );
    }
    if a.type_ == ActionType::Destroy {
        set("soft?", a.soft.into());
    }
    json
}
fn pipeline(p: &Pipeline) -> Json {
    let of = |test: fn(&ActionStep) -> bool| list(p.steps.iter().filter(|s| test(s)), step);
    json!({
        "entity": "Ash.Resource.Pipeline",
        "name": atom(p.name),
        "description": quoted(&p.description),
        "changes": of(|s| matches!(s, ActionStep::Change(_))),
        "validations": of(|s| matches!(s, ActionStep::Validation(_))),
        "preparations": of(|s| matches!(s, ActionStep::Preparation(_))),
    })
}
fn custom_input(i: &CustomInput) -> Json {
    let mut json = argument("Ash.Resource.Interface.CustomInput", &i.argument);
    let object = json.as_object_mut().unwrap();
    object.remove("public?");
    object.insert(
        "transform".into(),
        match (&i.transform_to, &i.transform_using) {
            (None, None) => Json::Null,
            (to, using) => json!({
                "entity": "Ash.Resource.Interface.CustomInput.Transform",
                "to": option(*to, atom),
                "using": using.is_some(),
            }),
        },
    );
    json
}
fn interface(i: &Interface) -> Json {
    json!({
        "entity": "Ash.Resource.Interface",
        "name": atom(i.name),
        "action": atom(i.action),
        "get?": i.get,
        "get_by": atoms(&i.get_by),
        "get_by_identity": option(i.get_by_identity, atom),
        "not_found_error?": i.not_found_error,
        "args": list(&i.args, |arg| match arg {
            InterfaceArg::Required(name) => json!({"arg": format!("{name:?}")}),
            InterfaceArg::Optional(name) => json!({"arg": format!("{{:optional, {name:?}}}")}),
        }),
        "custom_inputs": list(&i.custom_inputs, custom_input),
        "exclude_inputs": atoms(&i.exclude_inputs),
        "require_reference?": i.require_reference,
        "namespace": option(i.namespace, atom),
        "default_options": i.default_options.is_some(),
        "functions": list(&i.functions, |f| match f {
            InterfaceFunction::Subject => ":subject",
            InterfaceFunction::Can => ":can",
            InterfaceFunction::CanQuestion => ":can?",
            InterfaceFunction::Action => ":action",
            InterfaceFunction::ActionBang => ":action!",
        }.into()),
    })
}
fn calculation_interface(i: &CalculationInterface) -> Json {
    fn show(arg: &CalculationInterfaceArg) -> String {
        use CalculationInterfaceArg::*;
        match arg {
            Name(name) => format!("{name:?}"),
            Arg(name) => format!("{{:arg, {name:?}}}"),
            Ref(name) => format!("{{:ref, {name:?}}}"),
            Record => ":_record".into(),
            Optional(inner) => format!("{{:optional, {}}}", show(inner)),
            OptionalWithDefault(inner, value) => {
                format!("{{:optional, {}, {value:?}}}", show(inner))
            }
        }
    }
    json!({
        "entity": "Ash.Resource.CalculationInterface",
        "name": atom(i.name),
        "calculation": atom(i.calculation),
        "args": list(&i.args, |arg| json!({"arg": show(arg)})),
        "exclude_inputs": atoms(&i.exclude_inputs),
        "custom_inputs": list(&i.custom_inputs, custom_input),
        "namespace": option(i.namespace, atom),
    })
}

// -------------------------------------------------------------------------------------- Policies

/// The original adds how a check is used to its options.
fn check_ref(check: &CheckRef) -> Json {
    let mut opts = check.opts();
    if check.field_policy {
        opts.put("ash_field_policy?", true);
    }
    if let Some(access_type) = check.access_type {
        opts.put(
            "access_type",
            match access_type {
                AccessType::Strict => ash::atom!("strict"),
                AccessType::Filter => ash::atom!("filter"),
                AccessType::Runtime => ash::atom!("runtime"),
            },
        );
    }
    implementation(check.name(), &opts)
}
fn check(c: &PolicyCheck) -> Json {
    json!({
        "entity": "Ash.Policy.Check",
        "type": format!(":{}", c.effect.as_str()),
        "check": check_ref(&c.check),
    })
}
fn access_type(value: AccessType) -> Json {
    match value {
        AccessType::Strict => ":strict",
        AccessType::Filter => ":filter",
        AccessType::Runtime => ":runtime",
    }
    .into()
}
fn policy(p: &policy::Policy) -> Json {
    json!({
        "entity": "Ash.Policy.Policy",
        "condition": list(&p.condition, check_ref),
        "policies": list(&p.checks, check),
        "bypass?": p.bypass,
        "description": quoted(&p.description),
        "access_type": option(p.access_type, access_type),
        "error_message": match &p.error_message {
            None => Json::Null,
            Some(policy::ErrorMessage::Text(text)) => format!("\"{text}\"").into(),
            Some(policy::ErrorMessage::Function(_)) => "function/2".into(),
        },
    })
}
fn field_policy(p: &FieldPolicy) -> Json {
    json!({
        "entity": "Ash.Policy.FieldPolicy",
        "access_type": ":filter",
        "fields": match &p.fields {
            FieldSelection::Fields(names) => atoms(names),
            other => format!("{other:?}").into(),
        },
        "condition": list(&p.condition, check_ref),
        "policies": list(&p.checks, check),
        "bypass?": p.bypass,
        "description": quoted(&p.description),
    })
}
fn policies(resource: Resource) -> Json {
    if !policy::info::uses_policies(resource) {
        return Json::Null;
    }
    json!({
        "default_access_type": access_type(policy::info::default_access_type(resource)),
        "private_fields": match policy::info::private_fields_policy(resource) {
            PrivateFields::Show => ":show",
            PrivateFields::Hide => ":hide",
            PrivateFields::Include => ":include",
        },
        "policies": list(policy::info::policies(None, resource).iter(), policy),
        "field_policies": list(policy::info::field_policies(resource).iter(), field_policy),
    })
}

// --------------------------------------------------------------------------------------- Pub sub

fn topic(part: &TopicPart) -> Json {
    match part {
        TopicPart::Text(text) => format!("\"{text}\"").into(),
        TopicPart::Field(name) => atom(*name),
        TopicPart::AnyOf(parts) => list(parts, topic),
        TopicPart::Nil => Json::Null,
    }
}
fn transform(transform: &Option<PublicationTransform>) -> Json {
    match transform {
        None => Json::Null,
        Some(PublicationTransform::Function(_)) => "function/1".into(),
        Some(PublicationTransform::Calculation(name)) => atom(*name),
    }
}
fn publication(p: &Publication) -> Json {
    let (action, type_) = match &p.on {
        PublishOn::Action(name) => (atom(*name), Json::Null),
        PublishOn::Type(type_) => (Json::Null, format!(":{}", type_.as_str()).into()),
    };
    json!({
        "entity": "Ash.Notifier.PubSub.Publication",
        "action": action,
        "type": type_,
        "topic": list(&p.topic, topic),
        "event": option(p.event.as_ref(), |event| event.clone().into()),
        "except": atoms(&p.except),
        "returns": option(p.returns.as_ref(), self::type_),
        "constraints": constraints(&p.constraints),
        "public?": p.public,
        "load": load(&p.load),
        "filter": p.filter.is_some(),
        "transform": transform(&p.transform),
        "dispatcher": option(p.dispatcher, atom),
        "previous_values?": p.previous_values,
    })
}
fn pub_sub(resource: Resource) -> Json {
    if !resource.notifiers().iter().any(|n| n.name() == "Ash.Notifier.PubSub") {
        return Json::Null;
    }
    let Some(dsl) = &resource.def().dsl.pub_sub else { return "missing".into() };
    json!({
        "broadcast_type": match dsl.broadcast_type {
            BroadcastType::Notification => ":notification",
            BroadcastType::PhoenixBroadcast => ":phoenix_broadcast",
            BroadcastType::Broadcast => ":broadcast",
        },
        "delimiter": dsl.delimiter,
        "filter": dsl.filter.as_ref().map(|_| "function/1"),
        "transform": transform(&dsl.transform),
        "name": option(dsl.name, atom),
        "prefix": dsl.prefix,
        "publications": list(publications(resource).iter(), publication),
    })
}
fn listener(l: &SignalListener) -> Json {
    json!({
        "entity": "Ash.Resource.SignalListener",
        "name": atom(l.name),
        "signal_module": l.signal_module.name().as_str(),
        "signal": atom(l.signal),
        "action": atom(l.action),
        "action_type": option(l.action_type, |t| format!(":{}", t.as_str()).into()),
        "resource": l.resource.as_str(),
        "description": quoted(&l.description),
        "argument": option(l.argument, atom),
        "inputs": option(l.inputs.as_ref(), |i| pairs(i)),
        "read_action": option(l.read_action, atom),
        "args": pairs(&l.args),
        "get_by": pairs(&l.get_by),
        "batch?": l.batch,
        "delivery": ["Ash.Signals.Delivery.Inline", []],
    })
}

// ------------------------------------------------------------------------------------- Documents

pub fn resource(resource: Resource) -> Json {
    let dsl = &resource.def().dsl;
    let fields: Vec<Atom> = resource.fields().iter().map(Field::name).collect();
    let attribute_names = |attributes: &[Arc<Attribute>]| names(attributes.iter().map(|a| &a.name));
    let defaults = |type_| {
        json!([
            attribute_names(resource.static_default_attributes(type_)),
            attribute_names(resource.lazy_matching_default_attributes(type_)),
            attribute_names(resource.lazy_non_matching_default_attributes(type_)),
        ])
    };
    let is_unrelated = |name: Atom| {
        resource
            .aggregate(name)
            .is_some_and(|aggregate| matches!(aggregate.target, AggregateTarget::Resource(_)))
    };
    let sortable = |test: &dyn Fn(Atom) -> bool| {
        names(fields.iter().filter(|name| !is_unrelated(**name) && test(**name)))
    };
    let temporal = resource.temporal_inner_type();
    json!({
        "name": resource.name().as_str(),
        "attributes": list(resource.attributes(), attribute),
        "relationships": list(resource.relationships(), relationship),
        "calculations": list(resource.calculations(), calculation),
        "aggregates": list(resource.aggregates(), aggregate),
        "identities": list(resource.identities(), identity),
        "actions": list(resource.actions(), |a| action(a)),
        "changes": list(&dsl.changes, change),
        "preparations": list(&dsl.preparations, preparation),
        "validations": list(&dsl.validations, validation),
        "pipelines": list(resource.pipelines(), pipeline),
        "interfaces": list(resource.interfaces(), interface),
        "calculation_interfaces": list(resource.calculation_interfaces(), calculation_interface),
        "policies": policies(resource),
        "pub_sub": pub_sub(resource),
        "listeners": list(resource.signal_listeners(), listener),
        "signals_out": list(resource.signals_out(), |s| s.name().to_string().into()),
        "info": {
            "domain": option(resource.domain(), |d| d.name().to_string().into()),
            "data_layer": resource.data_layer().name().as_str(),
            "authorizers": list(resource.authorizers(), |a| a.name().to_string().into()),
            "notifiers": list(resource.notifiers(), |n| n.name().to_string().into()),
            "embedded?": resource.is_embedded(),
            "description": resource.description(),
            "base_filter": expr(&resource.base_filter().cloned()),
            "default_context": map(resource.default_context()),
            "trace_name": resource.trace_name(),
            "short_name": resource.short_name().as_str(),
            "plural_name": option(resource.plural_name(), atom),
            "inspect_private_fields?": dsl.inspect_private_fields,
            "hide_inspect_fields": names(&dsl.hide_inspect_fields),
            "show_inspect_fields": option(dsl.show_inspect_fields.as_ref(), names),
            "atomic_validation_default_target_attribute":
                option(dsl.atomic_validation_default_target_attribute, atom),
            "define_interface?": resource.define_interface(),
            "code_interface_domain":
                option(resource.code_interface_domain(), |d| d.name().to_string().into()),
            "code_interface_namespace": option(resource.code_interface_namespace(), atom),
            "default_actions": default_actions(resource),
            "primary_key": names(resource.primary_key()),
            "unique_keys": list(resource.unique_keys(), |key| json!([
                match key.type_ {
                    UniqueKeyType::PrimaryKey => "primary_key",
                    UniqueKeyType::Identity => "identity",
                },
                names(&key.keys),
                key.nils_distinct,
            ])),
            "always_selected": sorted(resource.always_selected_attribute_names()),
            "selected_by_default":
                sorted(resource.attributes().iter().filter(|a| a.select_by_default).map(|a| a.name)),
            "attributes_to_require": attribute_names(resource.attributes_to_require()),
            "primary_key_simple_equality?": resource.primary_key_simple_equality(),
            "primary_key_simple_equality_comparable?":
                resource.primary_key_simple_equality_comparable(),
            "required_belongs_to":
                names(resource.required_belongs_to_relationships().map(|r| &r.name)),
            "protected_fields": sorted(resource.protected_fields()),
            "fields": names(&fields),
            "public_fields": list(resource.public_fields(), |f| f.name().to_string().into()),
            "primary_actions": {
                "create": primary(resource, ActionType::Create),
                "read": primary(resource, ActionType::Read),
                "update": primary(resource, ActionType::Update),
                "destroy": primary(resource, ActionType::Destroy),
                "action": primary(resource, ActionType::Action),
            },
            "multitenancy": [
                option(resource.multitenancy_strategy(), |s| match s {
                    MultitenancyStrategy::Context => ":context",
                    MultitenancyStrategy::Attribute => ":attribute",
                }.into()),
                option(resource.multitenancy_attribute(), atom),
                resource.multitenancy_global(),
            ],
            "temporal": [
                resource.is_temporal(),
                if resource.is_temporal() { json!(":context") } else { Json::Null },
                option(resource.temporal_attribute(), atom),
                option(resource.temporal_recorded_at(), atom),
                option(temporal.as_ref(), |(t, _)| type_(t)),
                temporal.as_ref().map_or(json!([]), |(_, c)| constraints(c)),
            ],
            "sortable": sortable(&|name| resource.sortable(name, false)),
            "publicly_sortable": sortable(&|name| resource.sortable(name, true)),
            "keyset_sortable":
                sortable(&|name| resource.sortable_with(name, false, PageType::Keyset)),
            "defaults": {
                "create": defaults(ActionType::Create),
                "update": defaults(ActionType::Update),
            },
            "aggregate_types": object(resource.aggregates().iter().map(|aggregate| {
                // The original also looks for the field when it does not matter for the type
                let is_related = match &aggregate.target {
                    AggregateTarget::Relationship(path) => {
                        aggregate.field.is_none() || resource.relationship_at(path).is_some()
                    }
                    AggregateTarget::Resource(_) => true,
                };
                let type_ = match resource.aggregate_type(aggregate) {
                    Ok((type_, _)) if is_related => self::type_(&type_),
                    _ => "error".into(),
                };
                (aggregate.name, type_)
            })),
            "reverse_relationships": object(resource.relationships().iter().map(|r| {
                (r.name, option(resource.reverse_relationship(&[r.name]), |path| atoms(&path)))
            })),
        },
        "action_info": object(resource.actions().iter().map(|action| {
            let write = !matches!(action.type_, ActionType::Read | ActionType::Action);
            let select = resource.action_select(action.name).unwrap_or_default();
            (action.name, json!({
                "inputs": sorted(resource.action_inputs(action.name).iter().copied()),
                "attributes_to_require":
                    attribute_names(resource.action_attributes_to_require(action.name)),
                "select": if write { sorted(select.iter().copied()) } else { Json::Null },
                "changes":
                    if write { resource.action_changes(action).len().into() } else { Json::Null },
            }))
        })),
    })
}
/// The manifests of all actions of a resource, as they are written: of what is public, and of
/// everything.
pub fn manifests(resource: Resource) -> Json {
    let entrypoints = || resource.actions().iter().map(|action| (resource, action.name));
    let manifest = |visibility| {
        let opts = ManifestOpts::new().action_entrypoints(entrypoints()).visibility(visibility);
        Manifest::generate(&opts).to_json_string(false)
    };
    json!({"public": manifest(Visibility::default()), "all": manifest(Visibility::ALL)})
}
fn object(entries: impl IntoIterator<Item = (Atom, Json)>) -> Json {
    Json::Object(entries.into_iter().map(|(name, value)| (name.to_string(), value)).collect())
}
fn primary(resource: Resource, type_: ActionType) -> Json {
    option(resource.primary_action(type_), |action| action.name.as_str().into())
}
fn default_actions(resource: Resource) -> Json {
    let actions = resource.default_actions();
    let name = |action: &DefaultAction| Value::atom(action.type_.as_atom());
    term(&Value::list(actions.iter().map(|action| match &action.accept {
        None => name(action),
        Some(Accept::All) => Value::tuple([name(action), Value::list([ash::atom!("*")])]),
        Some(Accept::Names(names)) => {
            Value::tuple([name(action), Value::list(names.iter().copied())])
        }
    })))
}

fn reference(reference: &ResourceReference) -> Json {
    let interfaces = reference.interfaces.iter().map(interface);
    let calculations = reference.calculation_interfaces.iter().map(calculation_interface);
    json!({
        "entity": "Ash.Domain.Dsl.ResourceReference",
        "resource": reference.resource.get().name().as_str(),
        "definitions": interfaces.chain(calculations).collect::<Vec<_>>(),
        "namespace": option(reference.namespace, atom),
    })
}
pub fn domain(domain: Domain) -> Json {
    json!({
        "name": domain.name().as_str(),
        "resources": list(domain.resources(), |r| r.name().to_string().into()),
        "references": list(domain.resource_references(), reference),
        "allow": domain.dsl.allow.is_some(),
        "allow_unregistered?": domain.allow_unregistered(),
        "authorize": match domain.authorize() {
            AuthorizeWhen::Always => ":always",
            AuthorizeWhen::ByDefault => ":by_default",
            AuthorizeWhen::WhenRequested => ":when_requested",
        },
        "description": domain.description(),
        "require_actor?": domain.require_actor(),
        "short_name": domain.short_name().as_str(),
        "trace_name": domain.trace_name(),
        "timeout": domain.timeout(),
        "event": atoms(&domain.telemetry_event_name(&["a", "b"])),
        "policies": list(domain.dsl.policies.resolve().iter(), policy),
    })
}
