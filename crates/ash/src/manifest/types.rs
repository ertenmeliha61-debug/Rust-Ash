use super::Resource;
use crate::types::structs::InstanceOf;
use crate::{Atom, Keyword, Labels, Map, TypeRef, Value};

/// What clients have to know about the values of a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeKind {
    String,
    CiString,
    Integer,
    Float,
    Decimal,
    Boolean,
    Uuid,
    Date,
    Time,
    TimeUsec,
    DateTime,
    UtcDatetime,
    UtcDatetimeUsec,
    NaiveDatetime,
    Duration,
    Binary,
    Atom,
    Term,
    Enum,
    Union,
    Resource,
    EmbeddedResource,
    Map,
    Struct,
    Array,
    Tuple,
    Keyword,
    /// An enum or new type, which is defined in [`Manifest::types`](super::Manifest::types).
    TypeRef,
    /// A custom type that nothing is known about.
    Unknown,
}
impl TypeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            TypeKind::String => "string",
            TypeKind::CiString => "ci_string",
            TypeKind::Integer => "integer",
            TypeKind::Float => "float",
            TypeKind::Decimal => "decimal",
            TypeKind::Boolean => "boolean",
            TypeKind::Uuid => "uuid",
            TypeKind::Date => "date",
            TypeKind::Time => "time",
            TypeKind::TimeUsec => "time_usec",
            TypeKind::DateTime => "datetime",
            TypeKind::UtcDatetime => "utc_datetime",
            TypeKind::UtcDatetimeUsec => "utc_datetime_usec",
            TypeKind::NaiveDatetime => "naive_datetime",
            TypeKind::Duration => "duration",
            TypeKind::Binary => "binary",
            TypeKind::Atom => "atom",
            TypeKind::Term => "term",
            TypeKind::Enum => "enum",
            TypeKind::Union => "union",
            TypeKind::Resource => "resource",
            TypeKind::EmbeddedResource => "embedded_resource",
            TypeKind::Map => "map",
            TypeKind::Struct => "struct",
            TypeKind::Array => "array",
            TypeKind::Tuple => "tuple",
            TypeKind::Keyword => "keyword",
            TypeKind::TypeRef => "type_ref",
            TypeKind::Unknown => "unknown",
        }
    }
}

/// A type with its constraints.
///
/// Enums, new types and embedded resources can refer to themselves, so where they are used, there is
/// only a reference to them: [`TypeKind::TypeRef`] or `resource_module`. The definitions are in
/// [`Manifest::types`](super::Manifest::types).
#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    pub kind: TypeKind,
    /// A short name, such as `String` or `TodoStatus`.
    pub name: String,
    /// `None` for arrays and unknown types.
    pub module: Option<TypeRef>,
    pub constraints: Keyword,
    /// Left for extensions to fill in. Fields and arguments say whether they can be `nil`.
    pub allow_nil: Option<bool>,
    /// Enums only: atoms or strings.
    pub values: Option<Vec<Value>>,
    /// Unions only.
    pub members: Option<Vec<Member>>,
    /// Resources and embedded resources only.
    pub resource_module: Option<crate::Resource>,
    /// Maps, structs and keyword lists with declared fields only.
    pub fields: Option<Vec<TypeField>>,
    /// Structs only.
    pub instance_of: Option<InstanceOf>,
    /// Arrays only.
    pub item_type: Option<Box<Type>>,
    /// Tuples only.
    pub element_types: Option<Vec<TypeField>>,
    /// The definition of an embedded resource, in [`Manifest::types`](super::Manifest::types) only.
    pub resource: Option<Box<Resource>>,
    pub custom: Map,
}

/// A field of a map, struct or keyword list, or an element of a tuple.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeField {
    pub name: Atom,
    pub type_: Type,
    pub allow_nil: bool,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    pub custom: Map,
}

/// One of the types of a union.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub name: Atom,
    pub type_: Type,
    pub description: Option<String>,
    /// The field that says which member a value belongs to.
    pub tag: Option<Atom>,
    pub tag_value: Option<Value>,
    pub custom: Map,
}

impl Type {
    pub fn new(kind: TypeKind, name: impl Into<String>, module: Option<TypeRef>) -> Self {
        Type {
            kind,
            name: name.into(),
            module,
            constraints: Keyword::new(),
            allow_nil: None,
            values: None,
            members: None,
            resource_module: None,
            fields: None,
            instance_of: None,
            item_type: None,
            element_types: None,
            resource: None,
            custom: Map::new(),
        }
    }
    /// The full name of the struct that values are an instance of, or else of the type.
    pub fn effective_module(&self) -> Option<Atom> {
        match (&self.instance_of, &self.module) {
            (Some(InstanceOf::Resource(resource)), _) => Some(resource.name()),
            (Some(InstanceOf::Struct(name)), _) => Some(*name),
            (None, module) => module.as_ref().map(TypeRef::name),
        }
    }
    /// The resource that values are records of.
    pub fn effective_resource(&self) -> Option<crate::Resource> {
        self.resource_module.or_else(|| self.instance_of?.resource())
    }
    /// Whether values are records.
    pub fn is_resource(&self) -> bool {
        matches!(self.kind, TypeKind::Resource | TypeKind::EmbeddedResource)
    }
    /// The declared fields, or the elements of a tuple.
    pub fn nested_fields(&self) -> &[TypeField] {
        let fields = self.fields.as_deref().unwrap_or_default();
        if fields.is_empty() { self.element_types.as_deref().unwrap_or_default() } else { fields }
    }
    pub fn has_fields(&self) -> bool {
        !self.nested_fields().is_empty()
    }
    pub fn find_field(&self, name: impl Into<Atom>) -> Option<&TypeField> {
        let name = name.into();
        self.nested_fields().iter().find(|field| field.name == name)
    }
    pub fn find_field_type(&self, name: impl Into<Atom>) -> Option<&Type> {
        self.find_field(name).map(|field| &field.type_)
    }
    /// The member of a union with this name.
    pub fn find_member(&self, name: impl Into<Atom>) -> Option<&Member> {
        let name = name.into();
        self.members.iter().flatten().find(|member| member.name == name)
    }
}
