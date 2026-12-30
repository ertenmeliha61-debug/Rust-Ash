//! Makes the types of the schema from the manifest.

use crate::defs::{Defs, EnumDef, Inputs, RecordDef, Source, text};
use crate::names::{Taken, camel, collision, pascal, screaming};
use crate::resolve;
use ash::expr::Operator;
use ash::manifest::{self, Argument, FieldKind, Rhs, TypeKind, generator};
use ash::policy::info::has_field_policies;
use ash::resource::{AggregateKind, Cardinality};
use ash::{Keyword, Result, atom};
use ash_api::{Api, Exposed};
use async_graphql::dynamic::{
    Enum, EnumItem, Field, InputObject, Object, Scalar, Type, TypeRef, Union,
};
use std::collections::HashMap;
use std::collections::hash_map::Entry;

const SCALARS: [(&str, &str); 9] = [
    ("BigInt", "A whole number that can have more than 32 bits. Sent as a number."),
    ("Decimal", "A decimal number. Sent as a string, and also accepted as a number."),
    ("Date", "A date such as `2025-01-31`."),
    ("Time", "A time of day such as `13:45:00`."),
    ("DateTime", "A point in time in ISO 8601, such as `2025-01-31T13:45:00Z`."),
    ("NaiveDateTime", "A date and time without an offset, such as `2025-01-31T13:45:00`."),
    ("Duration", "A duration in ISO 8601, such as `PT15M`."),
    ("Binary", "Bytes in Base64."),
    ("JSON", "Any JSON value."),
];

/// Which way values of a type go.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Way {
    In,
    Out,
}
/// What a type with some name was made for. The same thing can be there twice.
#[derive(PartialEq)]
enum Owner {
    Type(Box<manifest::Type>),
    Other(String),
}

pub(crate) struct Builder<'a> {
    pub api: &'a Api,
    pub types: Vec<Type>,
    pub defs: Defs,
    /// The names of all types, what has them, and how to call that in an error.
    owners: HashMap<String, (Owner, String)>,
}

/// Sets the description if there is one.
macro_rules! described {
    ($item:expr, $description:expr) => {{
        let item = $item;
        match $description {
            Some(description) => item.description(description),
            None => item,
        }
    }};
}
pub(crate) use described;

impl<'a> Builder<'a> {
    pub fn new(api: &'a Api) -> Result<Self> {
        let mut builder =
            Builder { api, types: vec![], defs: Defs::default(), owners: HashMap::new() };
        for name in ["Query", "Mutation", "Subscription", "Int", "Float", "String", "Boolean", "ID"]
        {
            builder.claim(
                name,
                Owner::Other(name.to_owned()),
                &format!("GraphQL's own `{name}`"),
            )?;
        }
        Ok(builder)
    }
    /// Whether the type still has to be made. Fails when something else has the name.
    fn claim(&mut self, name: &str, owner: Owner, what: &str) -> Result<bool> {
        match self.owners.entry(name.to_owned()) {
            Entry::Occupied(entry) if entry.get().0 == owner => Ok(false),
            Entry::Occupied(entry) => Err(collision(what, &entry.get().1, name)),
            Entry::Vacant(entry) => {
                // The same check of the letters as for all other names.
                Taken::default().take(name, what)?;
                entry.insert((owner, what.to_owned()));
                Ok(true)
            }
        }
    }
    /// Like [`claim`](Self::claim), for a type that there is once for some purpose.
    fn claim_for(&mut self, name: &str, what: &str) -> Result<bool> {
        self.claim(name, Owner::Other(what.to_owned()), what)
    }

    /// The type of a value, which can be `null`. `name` is for types that have none of their own, and
    /// `what` says in errors whose type it is.
    pub fn type_of(
        &mut self,
        type_: &manifest::Type,
        name: &str,
        what: &str,
        way: Way,
    ) -> Result<TypeRef> {
        Ok(match type_.kind {
            TypeKind::String | TypeKind::CiString | TypeKind::Atom => {
                TypeRef::named(TypeRef::STRING)
            }
            TypeKind::Integer => {
                let limit = |name| type_.constraints.get_int(name).map(i32::try_from);
                match (limit("min"), limit("max")) {
                    (Some(Ok(_)), Some(Ok(_))) => TypeRef::named(TypeRef::INT),
                    _ => self.scalar("BigInt")?,
                }
            }
            TypeKind::Float => TypeRef::named(TypeRef::FLOAT),
            TypeKind::Boolean => TypeRef::named(TypeRef::BOOLEAN),
            TypeKind::Uuid => TypeRef::named(TypeRef::ID),
            TypeKind::Decimal => self.scalar("Decimal")?,
            TypeKind::Date => self.scalar("Date")?,
            TypeKind::Time | TypeKind::TimeUsec => self.scalar("Time")?,
            TypeKind::DateTime | TypeKind::UtcDatetime | TypeKind::UtcDatetimeUsec => {
                self.scalar("DateTime")?
            }
            TypeKind::NaiveDatetime => self.scalar("NaiveDateTime")?,
            TypeKind::Duration => self.scalar("Duration")?,
            TypeKind::Binary => self.scalar("Binary")?,
            TypeKind::Enum => self.enum_(type_, name, what)?,
            TypeKind::Array => {
                let Some(item) = &type_.item_type else { return self.list_of_json() };
                let item = self.type_of(item, name, what, way)?;
                let can_be_nil = type_.constraints.get_bool(atom!("nil_items?")) == Some(true);
                // `async-graphql` has no way to say that an object in a list is `null`.
                let is_object = self.defs.objects.contains(item.type_name())
                    || self.defs.unions.contains_key(item.type_name());
                TypeRef::List(Box::new(if can_be_nil && !is_object { item } else { nn(item) }))
            }
            TypeKind::Union if type_.members.as_ref().is_some_and(|m| !m.is_empty()) => match way {
                Way::In => self.union_input(type_, name, what)?,
                Way::Out => self.union(type_, name, what)?,
            },
            TypeKind::Map | TypeKind::Struct | TypeKind::Keyword if type_.has_fields() => {
                self.map(type_, name, what, way)?
            }
            TypeKind::Resource => {
                let exposed = type_.effective_resource().and_then(|r| self.api.of_resource(r));
                match exposed.filter(|_| way == Way::Out) {
                    Some(exposed) => TypeRef::named(self.record(exposed)?),
                    None => self.scalar("JSON")?,
                }
            }
            TypeKind::EmbeddedResource => {
                let types = &self.api.manifest().types;
                let is_it = |definition: &&manifest::Type| {
                    let shape = definition.resource.as_ref();
                    shape.is_some_and(|shape| Some(shape.module) == type_.resource_module)
                };
                match types.iter().find(is_it) {
                    Some(definition) => self.embedded(definition, way)?,
                    None => self.scalar("JSON")?,
                }
            }
            TypeKind::TypeRef => {
                let mut types = self.api.manifest().types.iter();
                let definition = types
                    .find(|other| other.module == type_.module && other.kind != TypeKind::TypeRef);
                let Some(definition) = definition else { return self.scalar("JSON") };
                let what = format!("the type `{}`", full_name(definition));
                self.type_of(definition, &self.type_name(definition), &what, way)?
            }
            TypeKind::Tuple
            | TypeKind::Union
            | TypeKind::Map
            | TypeKind::Struct
            | TypeKind::Keyword
            | TypeKind::Term
            | TypeKind::Unknown => self.scalar("JSON")?,
        })
    }
    fn scalar(&mut self, name: &'static str) -> Result<TypeRef> {
        if self.claim_for(name, &format!("the scalar `{name}`"))? {
            let description = SCALARS.iter().find(|(scalar, _)| *scalar == name);
            let scalar = described!(Scalar::new(name), description.map(|(_, text)| *text));
            self.types.push(scalar.into());
        }
        Ok(TypeRef::named(name))
    }
    fn list_of_json(&mut self) -> Result<TypeRef> {
        Ok(TypeRef::List(Box::new(self.scalar("JSON")?)))
    }
    /// The short name, unless something else has it as well. `ash-api` does the same in JSON Schemas.
    fn type_name(&self, type_: &manifest::Type) -> String {
        let types = self.api.manifest().types.iter().filter(|other| other.name == type_.name);
        let records = self.api.resources().iter().filter(|e| e.shape.name == type_.name);
        pascal(if types.count() + records.count() > 1 { full_name(type_) } else { &type_.name })
    }
    pub fn record_name(&self, exposed: &Exposed) -> String {
        let same = self.api.resources().iter().filter(|e| e.shape.name == exposed.shape.name);
        pascal(if same.count() > 1 {
            exposed.resource.name().as_str()
        } else {
            &exposed.shape.name
        })
    }

    fn enum_(&mut self, type_: &manifest::Type, name: &str, what: &str) -> Result<TypeRef> {
        if self.claim(name, Owner::Type(Box::new(type_.clone())), what)? {
            let module = type_.module.as_ref().and_then(|module| module.module());
            let source = module.and_then(|module| module.enum_type());
            let mut item = Enum::new(name);
            let (mut def, mut taken) = (EnumDef::default(), Taken::default());
            for value in type_.values.iter().flatten() {
                let json = value.to_json();
                let shown = screaming(&text(&json));
                taken.take(&shown, format!("the value `{}` of {what}", text(&json)))?;
                let description = source.and_then(|source| source.description(value));
                item = item.item(described!(EnumItem::new(&shown), description));
                def.to_graphql.insert(text(&json).into_owned(), async_graphql::Name::new(&shown));
                def.to_ash.insert(shown, json);
            }
            self.types.push(item.into());
            self.defs.enums.insert(name.to_owned(), def);
        }
        Ok(TypeRef::named(name))
    }
    /// An enum of this crate, with the name of each value in Ash.
    fn own_enum(&mut self, name: &str, what: &str, values: &[(String, &str)]) -> Result<TypeRef> {
        if self.claim_for(name, what)? {
            let mut def = EnumDef::default();
            for (shown, value) in values {
                def.to_ash.insert(shown.clone(), (*value).into());
                def.to_graphql.insert((*value).to_owned(), async_graphql::Name::new(shown));
            }
            let items = values.iter().map(|(shown, _)| shown.as_str());
            self.types.push(Enum::new(name).items(items).into());
            self.defs.enums.insert(name.to_owned(), def);
        }
        Ok(TypeRef::named(name))
    }

    /// The name for the type of a member that has no name of its own.
    fn member_name(member: &manifest::Member, name: &str) -> String {
        let name = format!("{name}{}", pascal(member.name.as_str()));
        // An object can stand for the member. Everything else goes into one with this name.
        let is_object = matches!(member.type_.kind, TypeKind::Map | TypeKind::Keyword)
            || member.type_.kind == TypeKind::Struct;
        if is_object && member.type_.has_fields() { name } else { format!("{name}Value") }
    }
    fn union(&mut self, type_: &manifest::Type, name: &str, what: &str) -> Result<TypeRef> {
        if !self.claim(name, Owner::Type(Box::new(type_.clone())), what)? {
            return Ok(TypeRef::named(name));
        }
        // It can be a part of itself.
        self.defs.unions.insert(name.to_owned(), HashMap::new());
        let mut union = Union::new(name);
        let mut members: HashMap<String, (String, bool)> = HashMap::new();
        for member in type_.members.iter().flatten() {
            let of_member = format!("the member `{}` of {what}", member.name);
            let inner_name = Self::member_name(member, name);
            let inner = self.type_of(&member.type_, &inner_name, &of_member, Way::Out)?;
            let is_direct = matches!(&inner, TypeRef::Named(inner)
                if self.defs.objects.contains(&**inner)
                    && !members.values().any(|(other, _)| *other == **inner));
            let object = if is_direct {
                inner.type_name().to_owned()
            } else {
                let wrapper = format!("{name}{}", pascal(member.name.as_str()));
                if self.claim_for(&wrapper, &of_member)? {
                    let object =
                        Object::new(&wrapper).field(resolve::plain("value", "value", inner));
                    let object = described!(object, member.description.as_deref());
                    self.types.push(object.into());
                    self.defs.objects.insert(wrapper.clone());
                }
                wrapper
            };
            union = union.possible_type(&object);
            members.insert(member.name.to_string(), (object, !is_direct));
        }
        self.types.push(union.into());
        self.defs.unions.insert(name.to_owned(), members);
        Ok(TypeRef::named(name))
    }
    fn union_input(&mut self, type_: &manifest::Type, name: &str, what: &str) -> Result<TypeRef> {
        let input = format!("{name}Input");
        if self.claim(&input, Owner::Type(Box::new(type_.clone())), what)? {
            let mut inputs = Inputs::default();
            for member in type_.members.iter().flatten() {
                let of_member = format!("the member `{}` of {what}", member.name);
                let inner_name = Self::member_name(member, name);
                let inner = self.type_of(&member.type_, &inner_name, &of_member, Way::In)?;
                let (name, shown) = (member.name.as_str(), camel(member.name.as_str()));
                inputs.add(&shown, name, inner, member.description.as_deref(), of_member)?;
            }
            let object = InputObject::new(&input).description("Give exactly one of the fields.");
            let object = inputs.values.into_iter().fold(object.oneof(), InputObject::field);
            self.types.push(object.into());
            self.defs.union_inputs.insert(input.clone(), inputs.known);
        }
        Ok(TypeRef::named(input))
    }
    /// A map, struct or keyword list with declared fields.
    fn map(&mut self, type_: &manifest::Type, name: &str, what: &str, way: Way) -> Result<TypeRef> {
        let full = if way == Way::In { format!("{name}Input") } else { name.to_owned() };
        if !self.claim(&full, Owner::Type(Box::new(type_.clone())), what)? {
            return Ok(TypeRef::named(full));
        }
        if way == Way::Out {
            self.defs.objects.insert(full.clone());
        }
        let mut object = Object::new(&full);
        let mut inputs = Inputs::default();
        for field in type_.nested_fields() {
            let of_field = format!("`{}` of {what}", field.name);
            let inner_name = format!("{name}{}", pascal(field.name.as_str()));
            let mut inner = self.type_of(&field.type_, &inner_name, &of_field, way)?;
            if !field.allow_nil {
                inner = nn(inner);
            }
            let (name, shown) = (field.name.as_str(), camel(field.name.as_str()));
            let description = field.description.as_deref();
            if way == Way::Out {
                let field = resolve::plain(&shown, name, inner.clone());
                object = object.field(described!(field, description));
            }
            inputs.add(&shown, name, inner, description, of_field)?;
        }
        self.finish(object, inputs, way);
        Ok(TypeRef::named(full))
    }
    fn embedded(&mut self, definition: &'a manifest::Type, way: Way) -> Result<TypeRef> {
        let Some(shape) = definition.resource.as_deref() else { return self.scalar("JSON") };
        let name = self.type_name(definition);
        let what = format!("the embedded resource `{:?}`", shape.module);
        let full = if way == Way::In { format!("{name}Input") } else { name.clone() };
        // Without fields it can not be an object.
        let is_there = |field: &&manifest::Field| match way {
            Way::In => field.writable,
            // `ash-api` does not load the calculations of embedded resources.
            Way::Out => field.kind == FieldKind::Attribute,
        };
        if !shape.all_fields().any(|field| is_there(&field)) {
            return self.scalar("JSON");
        }
        if !self.claim_for(&full, &what)? {
            return Ok(TypeRef::named(full));
        }
        if way == Way::Out {
            self.defs.objects.insert(full.clone());
        }
        let mut object = described!(Object::new(&full), shape.description.as_deref());
        let mut inputs = Inputs::default();
        for field in shape.all_fields().filter(is_there) {
            let of_field = format!("`{}` of {what}", field.name);
            let inner_name = format!("{name}{}", pascal(field.name.as_str()));
            let mut inner = self.type_of(&field.type_, &inner_name, &of_field, way)?;
            // An update of an embedded resource does not need all fields, so Ash decides what is
            // missing.
            if way == Way::Out && !field.allow_nil && !has_field_policies(shape.module) {
                inner = nn(inner);
            }
            let (name, shown) = (field.name.as_str(), camel(field.name.as_str()));
            let description = field.description.as_deref();
            if way == Way::Out {
                let field = resolve::plain(&shown, name, inner.clone());
                object = object.field(described!(field, description));
            }
            inputs.add(&shown, name, inner, description, of_field)?;
        }
        self.finish(object, inputs, way);
        Ok(TypeRef::named(full))
    }
    /// Registers an object, or the input with the same name instead.
    fn finish(&mut self, object: Object, inputs: Inputs, way: Way) {
        match way {
            Way::Out => self.types.push(object.into()),
            Way::In => self.input_object(object.type_name(), inputs),
        }
    }
    pub fn input_object(&mut self, name: &str, inputs: Inputs) {
        let object = InputObject::new(name);
        let object = inputs.values.into_iter().fold(object, InputObject::field);
        self.types.push(object.into());
        self.defs.inputs.insert(name.to_owned(), inputs.known);
    }

    /// The type of a field of a resource.
    fn field_type(
        &mut self,
        exposed: &Exposed,
        field: &manifest::Field,
        way: Way,
    ) -> Result<TypeRef> {
        // Nobody has more records than that.
        if field.aggregate_kind == Some(AggregateKind::Count) {
            return Ok(TypeRef::named(TypeRef::INT));
        }
        let name = format!("{}{}", self.record_name(exposed), pascal(field.name.as_str()));
        let what = format!("`{}` of {}", field.name, called(exposed));
        self.type_of(&field.type_, &name, &what, way)
    }
    /// The type for the records of a resource.
    pub fn record(&mut self, exposed: &'a Exposed) -> Result<String> {
        let name = self.record_name(exposed);
        let what = called(exposed);
        if !self.claim_for(&name, &what)? {
            return Ok(name);
        }
        self.defs.objects.insert(name.clone());
        let shape = &exposed.shape;
        let mut taken = Taken::default();
        let mut object = described!(Object::new(&name), shape.description.as_deref());
        let public_key = shape.primary_key.iter().filter(|key| shape.field(**key).is_some());
        let mut def =
            RecordDef { key: public_key.map(ToString::to_string).collect(), ..Default::default() };
        // A field that the client may not see is `null`.
        let can_be_hidden = has_field_policies(exposed.resource);
        for field in shape.all_fields() {
            let (own, shown) = (field.name.as_str(), camel(field.name.as_str()));
            taken.take(&shown, format!("`{own}` of {what}"))?;
            let mut type_ = self.field_type(exposed, field, Way::Out)?;
            if !field.allow_nil && (field.primary_key || !can_be_hidden) {
                type_ = nn(type_);
            }
            let arguments = field.arguments.as_deref().unwrap_or_default();
            let (item, source) = if field.kind == FieldKind::Calculation && !arguments.is_empty() {
                let mut inputs = Inputs::default();
                let prefix = format!("{name}{}", pascal(own));
                self.arguments(&mut inputs, arguments, &prefix, &format!("`{own}` of {what}"))?;
                let known = inputs.known.clone();
                let item = resolve::calculation(&shown, own, inputs.known, type_);
                let item = inputs.values.into_iter().fold(item, Field::argument);
                (item, Source::Calculation(own.to_owned(), known))
            } else {
                (resolve::selected(&shown, own, type_), Source::Plain(own.to_owned()))
            };
            object = object.field(described!(item, field.description.as_deref()));
            def.fields.insert(shown, source);
        }
        for (relationship, destination) in self.api.relationships(exposed) {
            let (own, shown) = (relationship.name.as_str(), camel(relationship.name.as_str()));
            taken.take(&shown, format!("`{own}` of {what}"))?;
            let related = self.record(destination)?;
            let mut inputs = Inputs::default();
            let type_ = match relationship.cardinality {
                Cardinality::Many => {
                    let of = format!("the relationship `{own}` of {what}");
                    self.narrowing(&mut inputs, destination, &of)?;
                    self.paging(&mut inputs, &["limit", "offset"], &of)?;
                    let list = TypeRef::named_nn_list(&related);
                    if can_be_hidden { list } else { nn(list) }
                }
                _ => TypeRef::named(&related),
            };
            let item = resolve::selected(&shown, own, type_);
            let item = inputs.values.into_iter().fold(item, Field::argument);
            object = object.field(described!(item, relationship.description.as_deref()));
            def.fields.insert(shown, Source::Related(own.to_owned(), related, inputs.known));
        }
        if def.fields.is_empty() {
            let message = format!("{what} has no public field, so it can not have a GraphQL type");
            return Err(ash::AshError::framework(message));
        }
        self.types.push(object.into());
        self.defs.records.insert(name.clone(), def);
        Ok(name)
    }
    /// Adds the inputs of an action or calculation.
    pub fn arguments(
        &mut self,
        inputs: &mut Inputs,
        arguments: &[Argument],
        prefix: &str,
        what: &str,
    ) -> Result<()> {
        for argument in arguments {
            let own = argument.name.as_str();
            let of_argument = format!("the input `{own}` of {what}");
            let name = format!("{prefix}{}", pascal(own));
            let type_ = self.type_of(&argument.type_, &name, &of_argument, Way::In)?;
            let description = argument.description.as_deref();
            let type_ = if is_needed(argument) { nn(type_) } else { type_ };
            inputs.add(&camel(own), own, type_, description, of_argument)?;
        }
        Ok(())
    }
    /// The object for the inputs of an action, `None` when it has none.
    pub fn action_input(
        &mut self,
        exposed: &Exposed,
        action: &manifest::Action,
        name: &str,
        what: &str,
    ) -> Result<Option<TypeRef>> {
        if action.inputs.is_empty() {
            return Ok(None);
        }
        let mut inputs = Inputs::default();
        for input in &action.inputs {
            // The type of an attribute has the same name everywhere.
            let attribute = exposed.shape.field(input.name).filter(|f| f.type_ == input.type_);
            let prefix = match attribute {
                Some(_) => self.record_name(exposed),
                None => name.to_owned(),
            };
            self.arguments(&mut inputs, std::slice::from_ref(input), &prefix, what)?;
        }
        let full = format!("{name}Input");
        self.claim_for(&full, &format!("the inputs of {what}"))?;
        self.input_object(&full, inputs);
        let type_ = TypeRef::named(full);
        Ok(Some(if action.inputs.iter().any(is_needed) { nn(type_) } else { type_ }))
    }
    /// The arguments for the primary key, `None` when it is not public.
    pub fn key(&mut self, exposed: &Exposed) -> Result<Option<Inputs>> {
        let mut inputs = Inputs::default();
        for name in &exposed.shape.primary_key {
            let Some(field) = exposed.shape.field(*name) else { return Ok(None) };
            let type_ = nn(self.field_type(exposed, field, Way::In)?);
            let what = format!("`{name}` of {}", called(exposed));
            let description = field.description.as_deref();
            inputs.add(&camel(name.as_str()), name.as_str(), type_, description, what)?;
        }
        Ok((!inputs.values.is_empty()).then_some(inputs))
    }
    /// The object with the primary key.
    pub fn key_object(&mut self, exposed: &Exposed) -> Result<Option<String>> {
        let Some(key) = self.key(exposed)? else { return Ok(None) };
        let name = format!("{}Key", self.record_name(exposed));
        if self.claim_for(&name, &format!("the primary key of {}", called(exposed)))? {
            let mut object = Object::new(&name).description("The primary key of a record.");
            for own in &exposed.shape.primary_key {
                let shown = camel(own.as_str());
                let type_ = key.known[&shown].type_.clone();
                object = object.field(resolve::plain(&shown, own.as_str(), type_));
            }
            self.types.push(object.into());
            self.defs.objects.insert(name.clone());
        }
        Ok(Some(name))
    }
    /// The type for the keys that a client knows: the value itself if there is only one.
    pub fn key_input(&mut self, exposed: &Exposed) -> Result<Option<TypeRef>> {
        let Some(key) = self.key(exposed)? else { return Ok(None) };
        if let [only] = key.known.values().collect::<Vec<_>>()[..] {
            return Ok(Some(only.type_.clone()));
        }
        let name = format!("{}KeyInput", self.record_name(exposed));
        if self.claim_for(&name, &format!("the primary key of {}", called(exposed)))? {
            self.input_object(&name, key);
        }
        Ok(Some(nn(TypeRef::named(name))))
    }

    /// Adds the arguments `filter` and `sort`.
    pub fn narrowing(
        &mut self,
        inputs: &mut Inputs,
        exposed: &'a Exposed,
        what: &str,
    ) -> Result<()> {
        let filter = TypeRef::named(self.filter(exposed)?);
        inputs.add("filter", "filter", filter, None, format!("the filter of {what}"))?;
        if let Some(sort) = self.sort(exposed)? {
            let sort = TypeRef::named_nn_list(sort);
            inputs.add("sort", "sort", sort, None, format!("the order of {what}"))?;
        }
        Ok(())
    }
    /// Adds some of the arguments `limit`, `offset`, `after` and `before`.
    pub fn paging(&mut self, inputs: &mut Inputs, names: &[&str], what: &str) -> Result<()> {
        for name in names {
            let (type_, description) = match *name {
                "limit" => (TypeRef::INT, "How many records to read at most."),
                "offset" => (TypeRef::INT, "How many records to skip."),
                "after" => (TypeRef::STRING, "Read the records after a page: its `after`."),
                _ => (TypeRef::STRING, "Read the records before a page: its `before`."),
            };
            let what = format!("the argument `{name}` for the pages of {what}");
            inputs.add(name, name, TypeRef::named(type_), Some(description), what)?;
        }
        Ok(())
    }
    /// The type for filters of a resource.
    pub fn filter(&mut self, exposed: &'a Exposed) -> Result<String> {
        let name = format!("{}Filter", self.record_name(exposed));
        let what = called(exposed);
        if !self.claim_for(&name, &format!("the filter of {what}"))? {
            return Ok(name);
        }
        let mut inputs = Inputs::default();
        self.defs.filters.insert(name.clone());
        let list = TypeRef::named_nn_list(&name);
        for (connective, type_, description) in [
            ("and", list.clone(), "All of these have to match."),
            ("or", list, "One of these has to match."),
            ("not", TypeRef::named(&name), "This must not match."),
        ] {
            let what = format!("`{connective}` of every filter");
            inputs.add(connective, connective, type_, Some(description), what)?;
        }
        for field in exposed.shape.all_fields().filter(|field| can_do_without_arguments(field)) {
            let Some(type_) = self.operators(exposed, field)? else { continue };
            let own = field.name.as_str();
            inputs.add(&camel(own), own, type_, None, format!("`{own}` of {what}"))?;
        }
        for (relationship, destination) in self.api.relationships(exposed) {
            if relationship.filterable {
                let own = relationship.name.as_str();
                let type_ = TypeRef::named(self.filter(destination)?);
                let description = match relationship.cardinality {
                    Cardinality::Many => Some("At least one of the related records has to match."),
                    _ => None,
                };
                inputs.add(&camel(own), own, type_, description, format!("`{own}` of {what}"))?;
            }
        }
        self.input_object(&name, inputs);
        Ok(name)
    }
    /// The type with the operators and functions that a field can be compared with.
    fn operators(&mut self, exposed: &Exposed, field: &manifest::Field) -> Result<Option<TypeRef>> {
        let operators = field.filter_operators.iter().flatten().map(|operator| {
            let is_it = |known: &&Operator| known.symbol() == operator.name.as_str();
            (Operator::ALL.iter().find(is_it).map_or(operator.name, Operator::name), &operator.rhs)
        });
        let functions = field.filter_functions.iter().flatten().map(|f| (f.name, &f.rhs));
        let definition = self.api.manifest().types.iter().find(|definition| {
            field.type_.kind == TypeKind::TypeRef && definition.module == field.type_.module
        });
        let kind = definition.unwrap_or(&field.type_).kind;
        // Whole objects are not compared, but they can be missing.
        let (value, base) = match kind {
            TypeKind::Union
            | TypeKind::Map
            | TypeKind::Struct
            | TypeKind::Keyword
            | TypeKind::Tuple
            | TypeKind::Term
            | TypeKind::Unknown
            | TypeKind::Resource
            | TypeKind::EmbeddedResource => (None, "Presence".to_owned()),
            _ => {
                let value = self.field_type(exposed, field, Way::In)?;
                let name = value.type_name();
                let is_scalar = !self.defs.inputs.contains_key(name)
                    && !self.defs.union_inputs.contains_key(name)
                    && name != "JSON";
                match (is_scalar, kind) {
                    (false, _) => (None, "Presence".to_owned()),
                    (true, TypeKind::Array) => (Some(value.clone()), format!("{name}List")),
                    (true, TypeKind::CiString) => (Some(value.clone()), "CiString".to_owned()),
                    (true, _) => (Some(value.clone()), name.to_owned()),
                }
            }
        };
        let mut inputs = Inputs::default();
        let mut all: Vec<_> = operators.chain(functions).collect();
        all.dedup_by_key(|(name, _)| *name);
        let mut signature = String::new();
        for (name, rhs) in all {
            let type_ = match (&value, name.as_str(), rhs) {
                (_, "is_nil", _) => Some(TypeRef::named(TypeRef::BOOLEAN)),
                (None, ..) => None,
                // The value is one of the items here.
                (Some(TypeRef::List(item)), "has", _) => Some(nullable((**item).clone())),
                (Some(list @ TypeRef::List(_)), "eq" | "not_eq" | "intersects", _) => {
                    Some(list.clone())
                }
                (Some(TypeRef::List(_)), ..) => None,
                (Some(value), _, rhs) => self.right_side(value, rhs)?,
            };
            if let Some(type_) = type_ {
                signature.push_str(&format!(" {name}: {type_}"));
                let (own, shown) = (name.as_str(), camel(name.as_str()));
                inputs.add(&shown, own, type_, None, format!("the operator `{own}`"))?;
            }
        }
        if inputs.values.is_empty() {
            return Ok(None);
        }
        let what = format!("the filter with{signature}");
        let mut name = format!("{base}Filter");
        if self.owners.get(&name).is_some_and(|(owner, _)| *owner != Owner::Other(what.clone())) {
            let field = pascal(field.name.as_str());
            name = format!("{}{field}Filter", self.record_name(exposed));
        }
        if self.claim_for(&name, &what)? {
            self.defs.filters.insert(name.clone());
            self.input_object(&name, inputs);
        }
        Ok(Some(TypeRef::named(name)))
    }
    /// The type of what a value is compared with. `None` for what GraphQL has no type for.
    fn right_side(&mut self, value: &TypeRef, rhs: &Rhs) -> Result<Option<TypeRef>> {
        Ok(match rhs {
            Rhs::Same => Some(value.clone()),
            Rhs::Any => None,
            Rhs::Array(inner) => {
                self.right_side(value, inner)?.map(|item| TypeRef::List(Box::new(nn(item))))
            }
            Rhs::Concrete(type_) => {
                let type_ = generator::resolve_type(type_, &Keyword::new());
                let is_simple = matches!(
                    type_.kind,
                    TypeKind::String
                        | TypeKind::CiString
                        | TypeKind::Integer
                        | TypeKind::Float
                        | TypeKind::Decimal
                        | TypeKind::Boolean
                        | TypeKind::Date
                        | TypeKind::DateTime
                        | TypeKind::UtcDatetime
                        | TypeKind::UtcDatetimeUsec
                        | TypeKind::Duration
                );
                let name = "a filter";
                if is_simple { Some(self.type_of(&type_, name, name, Way::In)?) } else { None }
            }
        })
    }
    /// The type to sort by the fields of a resource, `None` when that is not possible.
    fn sort(&mut self, exposed: &Exposed) -> Result<Option<String>> {
        let record = self.record_name(exposed);
        let (name, what) = (format!("{record}Sort"), called(exposed));
        let mut taken = Taken::default();
        let mut fields = vec![];
        for field in exposed.shape.all_fields() {
            if field.sortable && can_do_without_arguments(field) {
                let shown = screaming(field.name.as_str());
                taken.take(&shown, format!("`{}` of {what}", field.name))?;
                fields.push((shown, field.name.as_str()));
            }
        }
        if fields.is_empty() {
            return Ok(None);
        }
        if self.claim_for(&name, &format!("the order of {what}"))? {
            let of_fields = format!("the fields to sort {what} by");
            let field = self.own_enum(&format!("{record}SortField"), &of_fields, &fields)?;
            // The prefixes that Ash has for them.
            let orders = [
                ("ASC".to_owned(), "+"),
                ("DESC".to_owned(), "-"),
                ("ASC_NULLS_FIRST".to_owned(), "++"),
                ("DESC_NULLS_LAST".to_owned(), "--"),
            ];
            let order = self.own_enum("SortOrder", "the directions to sort in", &orders)?;
            let mut inputs = Inputs::default();
            inputs.add("field", "field", nn(field), None, "the field".into())?;
            let description = Some("`ASC` if nothing is said.");
            inputs.add("order", "order", order, description, "the order".into())?;
            self.input_object(&name, inputs);
        }
        Ok(Some(name))
    }

    /// The type for a page of records.
    pub fn page(&mut self, exposed: &'a Exposed) -> Result<String> {
        let record = self.record(exposed)?;
        let name = format!("{record}Page");
        if self.claim_for(&name, &format!("the pages of {}", called(exposed)))? {
            let string = || TypeRef::named(TypeRef::STRING);
            let records = TypeRef::named_nn_list_nn(record);
            let more = resolve::plain("more", "more", TypeRef::named_nn(TypeRef::BOOLEAN));
            let after = resolve::plain("after", "after", string());
            let before = resolve::plain("before", "before", string());
            let count = resolve::plain("count", "count", TypeRef::named(TypeRef::INT));
            let object = Object::new(&name)
                .field(resolve::plain("records", "records", records))
                .field(more.description("Whether there are more records in this direction."))
                .field(after.description("Give this as `after` to read the next page."))
                .field(before.description("Give this as `before` to read the page before it."))
                .field(count.description(
                    "The number of all records that match. `null` when they can not be counted.",
                ));
            self.types.push(object.into());
            self.defs.objects.insert(name.clone());
        }
        Ok(name)
    }
    /// The type for what a subscription tells.
    pub fn change(&mut self, exposed: &'a Exposed) -> Result<String> {
        let record = self.record(exposed)?;
        let name = format!("{record}Change");
        if self.claim_for(&name, &format!("the changes of {}", called(exposed)))? {
            let kinds = [("CREATED", "created"), ("UPDATED", "updated"), ("GONE", "gone")];
            let kinds = kinds.iter().chain(&[("MISSED", "missed")]);
            let kinds: Vec<_> = kinds.map(|(shown, own)| ((*shown).to_owned(), *own)).collect();
            let kind = self.own_enum("ChangeKind", "the kinds of changes", &kinds)?;
            let kind = resolve::plain("kind", "kind", nn(kind)).description(
                "`GONE` is a record that was destroyed, does not match any more, or is out of sight. \
                 After `MISSED`, read everything again: there were too many changes.",
            );
            let record = resolve::plain("record", "record", TypeRef::named(record));
            let mut object = Object::new(&name)
                .field(kind)
                .field(record.description("The record, when it was created or updated."));
            if let Some(key) = self.key_object(exposed)? {
                let key = resolve::plain("key", "key", TypeRef::named(key));
                object = object.field(key.description("Which record it is. Not for `MISSED`."));
            }
            self.types.push(object.into());
            self.defs.objects.insert(name.clone());
        }
        Ok(name)
    }
}

pub(crate) fn nn(type_: TypeRef) -> TypeRef {
    match type_ {
        TypeRef::NonNull(_) => type_,
        type_ => TypeRef::NonNull(Box::new(type_)),
    }
}
fn nullable(type_: TypeRef) -> TypeRef {
    match type_ {
        TypeRef::NonNull(inner) => *inner,
        type_ => type_,
    }
}
pub(crate) fn called(exposed: &Exposed) -> String {
    format!("the resource `{:?}`", exposed.resource)
}
fn full_name(type_: &manifest::Type) -> &str {
    type_.module.as_ref().map_or(&type_.name, |module| module.name().as_str())
}
/// Whether a value has to be given, which must not be `nil` either.
fn is_needed(argument: &Argument) -> bool {
    !argument.allow_nil && argument.required.unwrap_or(!argument.has_default)
}
/// Filters and sorts have no place for the arguments of a calculation.
fn can_do_without_arguments(field: &manifest::Field) -> bool {
    !field.arguments.iter().flatten().any(is_needed)
}
