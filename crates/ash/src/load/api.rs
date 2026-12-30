//! Operations on load statements.

use super::*;
use crate::nesting::is_value_too_deep;
use crate::page::Page;
use crate::process::with_stack;
use crate::resource::info::Field;
use crate::types::TypeRef;
use crate::{AshError, ErrorKind, Keyword, Record, Result, Value};

impl LoadStatement {
    /// Combines two statements, merging nested loads of the same field.
    pub fn merge(mut self, other: LoadStatement) -> LoadStatement {
        for item in other {
            match self.0.iter().position(|existing| existing.same_target(&item)) {
                Some(at) => {
                    let existing = std::mem::replace(&mut self.0[at], LoadItem::All);
                    self.0[at] = existing.merge(item);
                }
                None => self.0.push(item),
            }
        }
        self
    }
    /// Reads a statement in the form it has in options, where it consists of plain values:
    /// `[:author, comments: [author: [:name]]]`. A string is the name of a field as well. Statements
    /// that nest deeper than [`Config::max_input_depth`](crate::config::Config::max_input_depth) are
    /// refused.
    pub fn from_value(value: &Value) -> Result<LoadStatement> {
        if is_value_too_deep(value) {
            return Err(AshError::new(ErrorKind::InvalidLoad).with("load", value.clone()));
        }
        LoadStatement::from_parts(value)
    }
    fn from_parts(value: &Value) -> Result<LoadStatement> {
        let invalid =
            |value: &Value| AshError::new(ErrorKind::InvalidLoad).with("load", value.clone());
        let nested = |value: &Value| with_stack(|| LoadStatement::from_parts(value));
        let named = |name: &Value, rest: &Value| -> Result<LoadItem> {
            let name = name.as_text().map(Atom::new).ok_or_else(|| invalid(name))?;
            Ok(match rest {
                Value::Map(args) => LoadItem::from((name, (**args).clone())),
                Value::Tuple(parts) => match parts.as_slice() {
                    [Value::Map(args), rest] => {
                        LoadItem::from((name, ((**args).clone(), nested(rest)?)))
                    }
                    _ => return Err(invalid(rest)),
                },
                Value::Opaque(query) if query.downcast_ref::<Query>().is_some() => {
                    let query = query.downcast_ref::<Query>().cloned();
                    LoadItem::from((name, query.ok_or_else(|| invalid(rest))?))
                }
                rest => LoadItem::from((name, nested(rest)?)),
            })
        };
        Ok(match value {
            Value::Nil => LoadStatement::new(),
            Value::Atom(name) if *name == "*" => LoadStatement(vec![LoadItem::All]),
            Value::Atom(_) | Value::Str(_) => LoadStatement(vec![named(value, &Value::Nil)?]),
            Value::Keyword(entries) => LoadStatement(
                entries
                    .iter()
                    .map(|(name, rest)| named(&Value::Atom(*name), rest))
                    .collect::<Result<_>>()?,
            ),
            Value::Tuple(parts) => match parts.as_slice() {
                [name, rest] => LoadStatement(vec![named(name, rest)?]),
                _ => return Err(invalid(value)),
            },
            Value::List(items) => {
                let mut statement = LoadStatement::new();
                for item in items.iter() {
                    statement.extend(nested(item)?);
                }
                statement
            }
            Value::Opaque(opaque) => {
                if let Some(calculation) = opaque.downcast_ref::<QueryCalculation>() {
                    LoadStatement::from(calculation.clone())
                } else if let Some(aggregate) = opaque.downcast_ref::<Aggregate>() {
                    LoadStatement::from(aggregate.clone())
                } else if let Some(statement) = opaque.downcast_ref::<LoadStatement>() {
                    statement.clone()
                } else {
                    return Err(invalid(value));
                }
            }
            other => return Err(invalid(other)),
        })
    }
}
impl LoadStatement {
    /// Whether the statement loads the field at a path of nested statements.
    pub fn contains_path(&self, path: &[Atom]) -> bool {
        let Some((first, rest)) = path.split_first() else { return true };
        self.0.iter().any(|item| {
            item.name() == Some(*first)
                && (rest.is_empty()
                    || match item {
                        LoadItem::Field { nested, query, .. } => {
                            nested.contains_path(rest)
                                || query.as_ref().is_some_and(|query| query.loading_path(rest))
                        }
                        LoadItem::Calculation(_, nested) => nested.contains_path(rest),
                        _ => false,
                    })
        })
    }
    /// The statement in the form it has in error messages.
    pub fn to_value(&self) -> Value {
        Value::list(self.0.iter().map(LoadItem::to_value))
    }
}
/// Load statements can be put into options, which consist of values.
impl From<LoadStatement> for Value {
    fn from(value: LoadStatement) -> Self {
        Value::opaque(value)
    }
}
impl LoadItem {
    /// Whether two items store their result in the same place.
    fn same_target(&self, other: &LoadItem) -> bool {
        use LoadItem::*;
        match (self, other) {
            (Field { name, as_, .. }, Field { name: other_name, as_: other_as, .. }) => {
                as_ == other_as && (name == other_name || as_.is_some())
            }
            (All, All) => true,
            (Calculation(calculation, _), Calculation(other, _)) => calculation.name == other.name,
            (Aggregate(aggregate), Aggregate(other)) => aggregate.name == other.name,
            _ => false,
        }
    }
    /// The item in the form it has in error messages: `:name`, or `{:name, ..}`.
    pub fn to_value(&self) -> Value {
        match self {
            LoadItem::All => Value::atom("*"),
            LoadItem::Field { name, args, nested, query, .. } => {
                let nested = (!nested.is_empty()).then(|| with_stack(|| nested.to_value()));
                let rest = match (args, query) {
                    (Some(args), _) => match nested {
                        Some(nested) => Value::from((args, nested)),
                        None => Value::from(args),
                    },
                    (None, Some(query)) => Value::opaque((**query).clone()),
                    (None, None) => match nested {
                        Some(nested) => nested,
                        None => return Value::Atom(*name),
                    },
                };
                Value::tuple([Value::Atom(*name), rest])
            }
            LoadItem::Calculation(calculation, _) => Value::opaque((**calculation).clone()),
            LoadItem::Aggregate(aggregate) => Value::opaque((**aggregate).clone()),
        }
    }
    /// Combines two items with the same target. What can only exist once is taken from `other`.
    fn merge(self, other: LoadItem) -> LoadItem {
        match (self, other) {
            (
                LoadItem::Field { args: old_args, nested: old_nested, query: old, page, .. },
                LoadItem::Field { name, args, nested, query, as_, page: new_page },
            ) => LoadItem::Field {
                name,
                as_,
                args: args.or(old_args),
                nested: old_nested.merge(nested),
                query: match (old, query) {
                    (Some(old), Some(new)) => Some(Box::new(old.merge_load(*new))),
                    (old, new) => new.or(old),
                },
                page: new_page.or(page),
            },
            (LoadItem::Calculation(_, old), LoadItem::Calculation(calculation, nested)) => {
                LoadItem::Calculation(calculation, old.merge(nested))
            }
            (_, other) => other,
        }
    }
}

/// Whether everything in a statement is loaded (`Ash.Resource.loaded?/3`). `value` is a record, a
/// list of records, or a page.
pub fn loaded(value: &Value, load: &LoadStatement, opts: &LoadedOpts) -> bool {
    match value {
        Value::NotLoaded(_) => false,
        _ if load.is_empty() => true,
        Value::Nil => opts.unknown,
        Value::Record(record) => load.iter().all(|item| record_loaded(record, item, opts)),
        Value::List(items) => all_or_any(items.iter(), opts, |item| loaded(item, load, opts)),
        Value::Opaque(opaque) => match opaque.downcast_ref::<Page>() {
            Some(page) => all_or_any(page.results.iter(), opts, |record| {
                load.iter().all(|item| record_loaded(record, item, opts))
            }),
            None => opts.unknown,
        },
        _ => opts.unknown,
    }
}
fn all_or_any<T>(
    mut items: impl Iterator<Item = T>,
    opts: &LoadedOpts,
    f: impl FnMut(T) -> bool,
) -> bool {
    if opts.any { items.any(f) } else { items.all(f) }
}

fn record_loaded(record: &Record, item: &LoadItem, opts: &LoadedOpts) -> bool {
    let resource = record.resource;
    match item {
        LoadItem::All => {
            resource.attribute_names().into_iter().all(|name| record.is_selected(name))
        }
        LoadItem::Calculation(calculation, nested) => {
            // The value may have been calculated with other arguments.
            let has_arguments = calculation
                .calc_name
                .and_then(|name| resource.calculation(name))
                .is_some_and(|calculation| !calculation.arguments.is_empty());
            if opts.strict && has_arguments {
                return false;
            }
            let value = match calculation.load {
                Some(field) => record.get(field),
                None => record.calculations.get(&calculation.name),
            };
            let type_ =
                calculation.type_.as_ref().map(|t| (t.clone(), calculation.constraints.clone()));
            loaded_on_type(value, nested, type_, opts)
        }
        LoadItem::Aggregate(aggregate) => {
            let value = match aggregate.load {
                Some(field) => record.get(field),
                None => record.aggregates.get(&aggregate.name),
            };
            loaded_on_type(value, &LoadStatement::new(), None, opts)
        }
        LoadItem::Field { name, nested, query, as_, .. } => {
            let nested = match query {
                Some(query) => &nested.clone().merge(query.load_statement()),
                None => nested,
            };
            match resource.field(*name) {
                Some(Field::Attribute(attribute)) => {
                    let type_ = (attribute.type_.clone(), attribute.constraints.clone());
                    record.is_selected(*name)
                        && loaded_on_type(record.get(*name), nested, Some(type_), opts)
                }
                Some(Field::Calculation(calculation)) => {
                    if opts.strict && !calculation.arguments.is_empty() {
                        return false;
                    }
                    let value = match as_ {
                        Some(name) => record.calculations.get_atom(*name),
                        None if calculation.field => record.get(*name),
                        None => record.calculations.get_atom(*name),
                    };
                    let type_ = (calculation.type_.clone(), calculation.constraints.clone());
                    loaded_on_type(value, nested, Some(type_), opts)
                }
                Some(Field::Aggregate(aggregate)) => {
                    let type_ = resource.aggregate_type(&aggregate).ok();
                    loaded_on_type(record.get(*name), nested, type_, opts)
                }
                Some(Field::Relationship(_)) => {
                    record.get(*name).is_some_and(|value| loaded(value, nested, opts))
                }
                None => opts.unknown,
            }
        }
    }
}
fn loaded_on_type(
    value: Option<&Value>,
    nested: &LoadStatement,
    type_: Option<(TypeRef, Keyword)>,
    opts: &LoadedOpts,
) -> bool {
    let Some(value) = value.filter(|value| !value.is_not_loaded()) else { return false };
    if nested.is_empty() {
        return true;
    }
    if value.is_nil() || value.as_list().is_some_and(|items| items.is_empty()) {
        return opts.unknown;
    }
    let Some((type_, constraints)) = type_ else { return opts.unknown };
    nested.paths().iter().all(|path| crate::types::loaded(&type_, value, path, &constraints, opts))
}

impl LoadStatement {
    /// The path to every field that is loaded, where a field with nested loads is only listed as a
    /// part of the paths to those.
    pub fn paths(&self) -> Vec<Vec<Atom>> {
        let mut paths = vec![];
        for item in &self.0 {
            let (name, nested) = match item {
                LoadItem::All => (Atom::new("*"), vec![]),
                LoadItem::Field { name, nested, query, .. } => {
                    let mut below = nested.paths();
                    if let Some(query) = query {
                        below.extend(query.load_statement().paths());
                    }
                    (*name, below)
                }
                LoadItem::Calculation(_, nested) => match item.name() {
                    Some(name) => (name, nested.paths()),
                    None => continue,
                },
                LoadItem::Aggregate(_) => match item.name() {
                    Some(name) => (name, vec![]),
                    None => continue,
                },
            };
            if nested.is_empty() {
                paths.push(vec![name]);
            }
            paths.extend(nested.into_iter().map(|below| [vec![name], below].concat()));
        }
        paths
    }
}
impl Record {
    /// Whether everything in a statement is loaded.
    pub fn is_loaded(&self, load: impl Into<LoadStatement>) -> bool {
        self.is_loaded_with(load, &LoadedOpts::default())
    }
    pub fn is_loaded_with(&self, load: impl Into<LoadStatement>, opts: &LoadedOpts) -> bool {
        load.into().iter().all(|item| record_loaded(self, item, opts))
    }
}
