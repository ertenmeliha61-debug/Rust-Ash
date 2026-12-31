use crate::manifest::{Member, Type, TypeField, TypeKind, last_segment};
use crate::types::composite::as_keyword;
use crate::types::constraints::type_from_value;
use crate::types::structs::InstanceOf;
use crate::types::{self, new_type};
use crate::{Atom, Keyword, Labels, Map, TypeRef, Value, atom};

/// The built in scalar types, and how they are called.
const PRIMITIVES: [(&str, TypeKind, &str); 24] = [
    ("Ash.Type.String", TypeKind::String, "String"),
    ("Ash.Type.CiString", TypeKind::CiString, "CiString"),
    ("Ash.Type.Integer", TypeKind::Integer, "Integer"),
    ("Ash.Type.Float", TypeKind::Float, "Float"),
    ("Ash.Type.Decimal", TypeKind::Decimal, "Decimal"),
    ("Ash.Type.Boolean", TypeKind::Boolean, "Boolean"),
    ("Ash.Type.UUID", TypeKind::Uuid, "UUID"),
    ("Ash.Type.UUIDv7", TypeKind::Uuid, "UUIDv7"),
    ("Ash.Type.Date", TypeKind::Date, "Date"),
    ("Ash.Type.Time", TypeKind::Time, "Time"),
    ("Ash.Type.TimeUsec", TypeKind::TimeUsec, "TimeUsec"),
    ("Ash.Type.DateTime", TypeKind::DateTime, "DateTime"),
    ("Ash.Type.UtcDatetime", TypeKind::UtcDatetime, "UtcDateTime"),
    ("Ash.Type.UtcDatetimeUsec", TypeKind::UtcDatetimeUsec, "UtcDateTimeUsec"),
    ("Ash.Type.NaiveDatetime", TypeKind::NaiveDatetime, "NaiveDateTime"),
    ("Ash.Type.Duration", TypeKind::Duration, "Duration"),
    ("Ash.Type.Binary", TypeKind::Binary, "Binary"),
    ("Ash.Type.UrlEncodedBinary", TypeKind::Binary, "UrlEncodedBinary"),
    ("Ash.Type.Term", TypeKind::Term, "Term"),
    ("Ash.Type.Atom", TypeKind::Atom, "Atom"),
    ("Ash.Type.Module", TypeKind::Atom, "Module"),
    ("Ash.Type.File", TypeKind::Term, "File"),
    ("Ash.Type.Function", TypeKind::Term, "Function"),
    ("Ash.Type.Vector", TypeKind::Term, "Vector"),
];

/// Describes a type as it is used by a field or an argument: enums and new types are references to
/// their [definition](resolve_definition).
pub fn resolve_type(type_: &TypeRef, constraints: &Keyword) -> Type {
    let module = match type_ {
        TypeRef::Array(inner) => {
            let items = constraints.get(atom!("items")).and_then(as_keyword).unwrap_or_default();
            return Type {
                constraints: constraints.clone(),
                item_type: Some(Box::new(resolve_type(inner, &items))),
                ..Type::new(TypeKind::Array, "Array", None)
            };
        }
        TypeRef::Module(module) => *module,
    };
    let name = module.name();
    let base = |kind, name: &str| Type {
        constraints: constraints.clone(),
        ..Type::new(kind, name, Some(type_.clone()))
    };
    if let Some((_, kind, short)) = PRIMITIVES.iter().find(|(primitive, ..)| *primitive == name) {
        return match constraints.get_list(atom!("one_of")) {
            Some(values) if *kind == TypeKind::Atom && !values.is_empty() => {
                Type { values: Some(values.to_vec()), ..base(TypeKind::Enum, "Enum") }
            }
            _ => base(*kind, short),
        };
    }
    if is_named_type(type_) {
        return base(TypeKind::TypeRef, &last_segment(name));
    }
    if let Some(resource) = module.embedded_resource() {
        return Type {
            resource_module: Some(resource),
            ..base(TypeKind::EmbeddedResource, &last_segment(resource.name()))
        };
    }
    let fields = || declared_fields(constraints);
    match name.as_str() {
        "Ash.Type.Union" => {
            Type { members: Some(members(constraints)), ..base(TypeKind::Union, "Union") }
        }
        "Ash.Type.Struct" => match InstanceOf::from_constraints(constraints) {
            Some(InstanceOf::Resource(resource)) => {
                let kind = match resource.is_embedded() {
                    true => TypeKind::EmbeddedResource,
                    false => TypeKind::Resource,
                };
                Type {
                    resource_module: Some(resource),
                    instance_of: Some(InstanceOf::Resource(resource)),
                    ..base(kind, &last_segment(resource.name()))
                }
            }
            instance_of => {
                let name = match instance_of {
                    Some(InstanceOf::Struct(name)) => last_segment(name),
                    _ => "Struct".to_owned(),
                };
                Type { instance_of, fields: fields(), ..base(TypeKind::Struct, &name) }
            }
        },
        "Ash.Type.Map" => Type { fields: fields(), ..base(TypeKind::Map, "Map") },
        "Ash.Type.Keyword" => Type { fields: fields(), ..base(TypeKind::Keyword, "Keyword") },
        "Ash.Type.Tuple" => Type { element_types: fields(), ..base(TypeKind::Tuple, "Tuple") },
        _ => base(TypeKind::Unknown, &last_segment(name)),
    }
}
/// [`resolve_type`] for something whose type may not be known.
pub(super) fn resolve_option(type_: Option<&TypeRef>, constraints: &Keyword) -> Type {
    match type_ {
        Some(type_) => resolve_type(type_, constraints),
        None => Type::new(TypeKind::Unknown, "Unknown", None),
    }
}

/// The definition of an enum or a new type. Types inside of it can be references again.
pub fn resolve_definition(type_: &TypeRef) -> Type {
    let Some(module) = type_.module() else { return resolve_type(type_, &Keyword::new()) };
    if let Some(enum_type) = module.enum_type() {
        let values = enum_type.values().into_iter().map(|value| value.value).collect();
        return Type {
            values: Some(values),
            ..Type::new(TypeKind::Enum, last_segment(module.name()), Some(type_.clone()))
        };
    }
    if module.new_type().is_none() {
        return resolve_type(type_, &Keyword::new());
    }
    let (subtype, constraints) = unwrap_new_type(type_, &Keyword::new());
    Type {
        module: Some(type_.clone()),
        name: last_segment(module.name()),
        ..resolve_type(&subtype, &constraints)
    }
}

/// Whether a type has its own definition in a manifest: enums and new types.
pub fn is_named_type(type_: &TypeRef) -> bool {
    type_.module().is_some_and(|m| m.enum_type().is_some() || m.new_type().is_some())
}

/// The type that a new type is based on, with all constraints. Other types are returned as they are.
pub fn unwrap_new_type(type_: &TypeRef, constraints: &Keyword) -> (TypeRef, Keyword) {
    if type_.module().and_then(types::Type::new_type).is_none() {
        return (type_.clone(), constraints.clone());
    }
    let initialized =
        types::init(type_, constraints.clone()).unwrap_or_else(|_| constraints.clone());
    let (subtype, mut constraints) = new_type::unwrap(type_, &initialized);
    // The own constraints of the type, which the subtype does not know.
    for (name, value) in initialized {
        constraints.put_new(name, value);
    }
    (subtype, constraints)
}

/// The entries of `fields` or `types`.
fn declared(constraints: &Keyword, key: Atom) -> Option<Vec<(Atom, Keyword)>> {
    let declared = constraints.get(key).and_then(as_keyword)?;
    let config = |config: &Value| as_keyword(config).unwrap_or_default().into_owned();
    Some(declared.iter().map(|(name, value)| (*name, config(value))).collect())
}
fn member_type(config: &Keyword) -> Type {
    let type_ = config.get(atom!("type")).and_then(type_from_value);
    let constraints = config.get(atom!("constraints")).and_then(as_keyword).unwrap_or_default();
    resolve_option(type_.as_ref(), &constraints)
}
fn description(config: &Keyword) -> Option<String> {
    config.get_str(atom!("description")).map(str::to_owned)
}
fn labels(config: &Keyword) -> Labels {
    config.get_keyword(atom!("labels")).map(Labels::from_keyword).unwrap_or_default()
}
fn declared_fields(constraints: &Keyword) -> Option<Vec<TypeField>> {
    let field = |(name, config): (Atom, Keyword)| TypeField {
        name,
        type_: member_type(&config),
        allow_nil: config.get_bool(atom!("allow_nil?")) != Some(false),
        description: description(&config),
        labels: labels(&config),
        custom: Map::new(),
    };
    Some(declared(constraints, atom!("fields"))?.into_iter().map(field).collect())
}
fn members(constraints: &Keyword) -> Vec<Member> {
    let member = |(name, config): (Atom, Keyword)| Member {
        name,
        type_: member_type(&config),
        description: description(&config),
        tag: config.get_atom(atom!("tag")),
        tag_value: config.get(atom!("tag_value")).filter(|value| !value.is_nil()).cloned(),
        custom: Map::new(),
    };
    declared(constraints, atom!("types")).unwrap_or_default().into_iter().map(member).collect()
}
