//! Which fields of a record a client wants, and what it gets.

use crate::{Api, ClientError, Exposed, List, Problem};
use ash::load::LoadItem;
use ash::manifest::FieldKind;
use ash::process::with_stack;
use ash::resource::Cardinality;
use ash::{Atom, LoadStatement, Query, Record, Value};
use serde_json::{Map as JsonMap, Value as Json};

/// The fields that a client wants. An empty selection has all public attributes that are selected by
/// default, and nothing that has to be loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection(pub Vec<Selected>);

/// A field, calculation, aggregate or relationship.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selected {
    pub name: String,
    /// The name in the result, when it is another one.
    pub alias: Option<String>,
    /// The arguments of a calculation.
    pub args: JsonMap<String, Json>,
    /// What to read of a relationship to many.
    pub list: List,
    /// The fields of related records and embedded resources.
    pub nested: Selection,
}
impl Selected {
    pub fn new(name: impl Into<String>) -> Self {
        Selected { name: name.into(), ..Default::default() }
    }
    /// The name in the result.
    pub fn key(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
}
impl Selection {
    /// Reads `id,title,author.name,comments.author.name`. Refuses what is far too long or too deep for any
    /// [`Limits`](crate::Limits), since everything that works with a selection is recursive.
    pub fn parse(text: &str) -> Result<Selection, ClientError> {
        let mut selection = Selection::default();
        let mut count = 0;
        for path in text.split(',').map(str::trim).filter(|path| !path.is_empty()) {
            let mut current = &mut selection;
            for (depth, name) in path.split('.').enumerate() {
                count += 1;
                if depth >= MAX_PARSED_DEPTH || count > MAX_PARSED_NAMES {
                    return Err(too_large());
                }
                let known = current.0.iter().position(|selected| selected.name == name);
                let index = known.unwrap_or_else(|| {
                    current.0.push(Selected::new(name));
                    current.0.len() - 1
                });
                current = &mut current.0[index].nested;
            }
        }
        Ok(selection)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Whether it has at most this many levels, and takes its fields from those that are left.
    fn fits(&self, levels: usize, left: &mut usize) -> bool {
        if self.is_empty() {
            return true;
        }
        if levels == 0 || self.0.len() > *left {
            return false;
        }
        *left -= self.0.len();
        self.0.iter().all(|selected| selected.nested.fits(levels - 1, left))
    }
}
const MAX_PARSED_DEPTH: usize = 64;
const MAX_PARSED_NAMES: usize = 2000;
fn too_large() -> ClientError {
    ClientError::invalid(Problem::new("too_large", "too many fields are selected").field("fields"))
}

impl Api {
    /// Refuses selections that are too deep or too large, before anything else is done with them.
    pub(crate) fn check_size(&self, selection: &Selection) -> Result<(), ClientError> {
        let limits = &self.0.limits;
        let mut left = limits.max_fields;
        selection.fits(limits.max_depth, &mut left).then_some(()).ok_or_else(too_large)
    }
    /// What to select and load for a selection.
    pub(crate) fn wanted(
        &self,
        exposed: &Exposed,
        selection: &Selection,
    ) -> Result<(Vec<Atom>, LoadStatement), ClientError> {
        let shape = &exposed.shape;
        let mut attributes = shape.primary_key.clone();
        let mut load = LoadStatement::new();
        if selection.is_empty() {
            let default =
                shape.fields_by_kind(FieldKind::Attribute).filter(|f| f.select_by_default);
            attributes.extend(default.map(|field| field.name));
        }
        for (index, selected) in selection.0.iter().enumerate() {
            let earlier = &selection.0[..index];
            if earlier.iter().any(|other| other.key() == selected.key() && other != selected) {
                let problem = Problem::new("invalid", "is selected in different ways");
                return Err(ClientError::invalid(problem.field(selected.key())));
            }
            let unknown = || ClientError::unknown_field(&selected.name);
            let name = Atom::existing(&selected.name).ok_or_else(unknown)?;
            if let Some(field) = shape.field(name) {
                if field.kind == FieldKind::Attribute {
                    attributes.push(name);
                    continue;
                }
                let mut item = LoadItem::field(name);
                if let LoadItem::Field { args, as_, .. } = &mut item {
                    let arguments = field.arguments.as_deref().unwrap_or_default();
                    for given in selected.args.keys() {
                        if !arguments.iter().any(|argument| argument.name.as_str() == given) {
                            let problem = Problem::new("unknown_input", "there is no such input");
                            return Err(ClientError::invalid(problem.field(given)));
                        }
                    }
                    if !selected.args.is_empty() {
                        *args = Some(self.input(arguments, selected.args.clone()));
                    }
                    // Aggregates have no arguments, so they are always the same.
                    *as_ = (field.kind == FieldKind::Calculation).then(|| loaded_as(index));
                }
                load.push(item);
                continue;
            }
            let destination = self.related(exposed, name).ok_or_else(unknown)?;
            // Ash keeps the related records under the name of the relationship.
            let is_other = |other: &Selected| {
                other.name == selected.name
                    && (&other.list, &other.nested) != (&selected.list, &selected.nested)
            };
            if earlier.iter().any(is_other) {
                let problem = Problem::new("invalid", "is selected in different ways");
                return Err(ClientError::invalid(problem.field(&selected.name)));
            }
            let mut query = self.select(destination, &selected.nested)?;
            if shape.relationship(name).is_some_and(|r| r.cardinality == Cardinality::Many) {
                query = self.narrow(query, destination, &selected.list)?;
                query = query.limit(self.page_size(selected.list.limit)?);
                if let Some(offset) = selected.list.offset {
                    query = query.offset(offset);
                }
            }
            load.push((name, query));
        }
        attributes.sort();
        attributes.dedup();
        Ok((attributes, load))
    }
    fn default_selection(&self, exposed: &Exposed) -> Selection {
        let fields = exposed.shape.fields_by_kind(FieldKind::Attribute);
        let default = fields.filter(|field| field.select_by_default);
        Selection(default.map(|field| Selected::new(field.name.as_str())).collect())
    }
    pub(crate) fn select(
        &self,
        exposed: &Exposed,
        selection: &Selection,
    ) -> Result<Query, ClientError> {
        let (attributes, load) = self.wanted(exposed, selection)?;
        let names: Vec<&str> = attributes.iter().map(Atom::as_str).collect();
        Ok(Query::new(exposed.resource).select(&names).load(load))
    }

    /// A record as the client may see it: the selected fields, and never one that is not public.
    pub fn show(&self, record: &Record, selection: &Selection) -> Json {
        with_stack(|| {
            let mut shown = JsonMap::new();
            let exposed = self.of_resource(record.resource);
            let default;
            let selection = match (selection.is_empty(), exposed) {
                (false, _) => selection,
                (true, Some(exposed)) => {
                    default = self.default_selection(exposed);
                    &default
                }
                (true, None) => {
                    let public = record.resource.public_attributes();
                    default = Selection(public.map(|a| Selected::new(a.name.as_str())).collect());
                    &default
                }
            };
            for (index, selected) in selection.0.iter().enumerate() {
                let Some(name) = Atom::existing(&selected.name) else { continue };
                if !is_public(record, name) {
                    continue;
                }
                let loaded = record.calculations.get_atom(loaded_as(index));
                let value = loaded.cloned().unwrap_or_else(|| record.value(name));
                if !matches!(value, Value::NotLoaded(_)) {
                    shown.insert(
                        selected.key().to_owned(),
                        self.show_value(&value, &selected.nested),
                    );
                }
            }
            Json::Object(shown)
        })
    }
    /// A value as the client may see it. Unions are `{"type", "value"}`, and hidden fields are `null`.
    /// The selection is for records, and for lists of them.
    pub fn show_value(&self, value: &Value, selection: &Selection) -> Json {
        let show = |value: &Value| with_stack(|| self.show_value(value, selection));
        // A selection is about records. What else is inside of a value is shown as a whole.
        let show_all = |value: &Value| with_stack(|| self.show_value(value, &Selection::default()));
        match value {
            Value::Record(record) => self.show(record, selection),
            Value::List(items) | Value::Tuple(items) => items.iter().map(show).collect(),
            Value::Map(map) => {
                let entries = map.iter().map(|(key, value)| (key.to_string(), show_all(value)));
                Json::Object(entries.collect())
            }
            Value::Keyword(fields) => {
                let entries = fields.iter().map(|(key, value)| (key.to_string(), show_all(value)));
                Json::Object(entries.collect())
            }
            Value::Struct(value) => {
                let entries =
                    value.fields.iter().map(|(key, value)| (key.to_string(), show_all(value)));
                Json::Object(entries.collect())
            }
            Value::Union(union) => {
                let mut shown = JsonMap::new();
                shown.insert("type".into(), union.type_name.as_str().into());
                shown.insert("value".into(), show_all(&union.value));
                Json::Object(shown)
            }
            Value::Float(float) if !float.is_finite() => Json::Null,
            value => value.to_json(),
        }
    }
}
/// The name that a calculation is loaded as, so that the same one with other arguments does
/// not get in its way. An atom stays forever, so this must not have anything that comes from a client.
fn loaded_as(index: usize) -> Atom {
    Atom::new(&format!("api_{index}"))
}
fn is_public(record: &Record, name: Atom) -> bool {
    let resource = record.resource;
    resource.public_attributes().any(|attribute| attribute.name == name)
        || resource.public_relationships().any(|relationship| relationship.name == name)
        || resource.public_calculations().any(|calculation| calculation.name == name)
        || resource.public_aggregates().any(|aggregate| aggregate.name == name)
}
