//! Loading of what notifiers need.
//!
//! What a notifier asks for with [`Notifier::load`] is not loaded on the result of the action, but
//! by a calculation per notifier. That way nothing appears on the result that the caller did not ask
//! for, equal dependencies are only loaded once, and each notifier only sees its own.

use super::{Notification, Notifier, notifiers_of};
use crate::load::{LoadItem, LoadStatement};
use crate::query::CalculateOpts;
use crate::resource::calculation::Calculation;
use crate::{Action, Atom, CalculationContext, Keyword, Map, Query, Record, Resource, Value, atom};
use std::borrow::Cow;

/// Loads a statement, and gives a map with the loaded values.
#[derive(Clone, Debug)]
pub struct NotifierDependencies {
    pub statement: LoadStatement,
    /// The name of the notifier it is for.
    pub notifier: Option<Atom>,
}
impl Calculation for NotifierDependencies {
    fn name(&self) -> Atom {
        atom!("Ash.Notifier.NotifierDependencies")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("statement", format!("{:?}", self.statement))
            .with("notifier", self.notifier)
    }
    fn load(&self, _query: &Query, _context: &CalculationContext) -> LoadStatement {
        self.statement.clone()
    }
    fn calculate(
        &self,
        records: &[Record],
        _context: &CalculationContext,
    ) -> crate::Result<Option<Vec<Value>>> {
        Ok(Some(records.iter().map(|r| Value::map(loaded_values(r, &self.statement))).collect()))
    }
}

/// The values of everything a statement loads, by name.
fn loaded_values(record: &Record, statement: &LoadStatement) -> Map {
    let mut values = Map::new();
    let named = |name: Atom| {
        let calculated = || record.calculations.get_atom(name).cloned();
        record.get(name).cloned().or_else(calculated).unwrap_or(Value::Nil)
    };
    for item in statement.iter() {
        match item {
            LoadItem::Field { as_: Some(name), .. } => {
                let key = Value::Atom(*name);
                let value = record.calculations.get(&key).or_else(|| record.aggregates.get(&key));
                values.insert(key.clone(), value.cloned().unwrap_or(Value::Nil));
            }
            LoadItem::Field { name, .. } => {
                values.put(*name, named(*name));
            }
            LoadItem::All => {
                for name in record.resource.attribute_names() {
                    values.put(name, record.value(name));
                }
            }
            LoadItem::Calculation(calculation, _) => {
                let value = match calculation.load {
                    Some(field) => record.value(field),
                    None => {
                        record.calculations.get(&calculation.name).cloned().unwrap_or(Value::Nil)
                    }
                };
                values.insert(calculation.name.clone(), value);
            }
            LoadItem::Aggregate(aggregate) => {
                let value = record.aggregates.get(&aggregate.name).cloned();
                let value = value.or_else(|| aggregate.name.as_atom().map(named));
                values.insert(aggregate.name.clone(), value.unwrap_or(Value::Nil));
            }
        }
    }
    values
}

/// Puts loaded values where a notifier expects them: attributes, relationships and aggregates in
/// their field, calculations in `record.calculations`.
pub(super) fn place_values(record: &mut Record, values: &Map, statement: &LoadStatement) {
    for (key, value) in values {
        let calculation = statement.iter().find_map(|item| match item {
            LoadItem::Calculation(calculation, _) if calculation.name == *key => Some(calculation),
            _ => None,
        });
        let in_field = match (calculation, key.as_atom()) {
            (Some(calculation), Some(_)) => calculation.load.is_some(),
            (None, Some(name)) => {
                let resource = record.resource;
                resource.attribute(name).is_some()
                    || resource.relationship(name).is_some()
                    || resource.aggregate(name).is_some()
            }
            _ => false,
        };
        match key.as_atom() {
            Some(name) if in_field => {
                record.put(name, value.clone());
            }
            _ => {
                record.calculations.insert(key.clone(), value.clone());
            }
        }
    }
}

/// The name the dependencies of a notifier are stored under.
fn key(notifier: &dyn Notifier) -> Value {
    Value::tuple([atom!("Ash.Notifier.NotifierDependencies"), notifier.name()])
}
/// The notifiers that need something, with what they need.
fn statements(
    notifiers: &[&'static dyn Notifier],
    resource: Resource,
    action: &Action,
) -> Vec<(&'static dyn Notifier, LoadStatement)> {
    let statements = notifiers.iter().map(|n| (*n, n.load(resource, action)));
    statements.filter(|(_, statement)| !statement.is_empty()).collect()
}
/// Adds a calculation for each notifier to a query.
fn with_dependencies(
    query: Query,
    statements: &[(&'static dyn Notifier, LoadStatement)],
    source_context: &Map,
) -> Query {
    statements.iter().fold(query, |query, (notifier, statement)| {
        let calculation =
            NotifierDependencies { statement: statement.clone(), notifier: Some(notifier.name()) };
        let mut context = query.build_context();
        context.source_context = source_context.clone();
        let opts = CalculateOpts { context: Some(context), ..Default::default() };
        query.calculate_with(key(*notifier), "map", calculation, Map::new(), opts)
    })
}

/// A query that loads what the notifiers of an action need, if they need anything. Its
/// calculations are added to the query that loads on the results of the action, so that everything
/// is loaded at once.
pub fn notifier_calculation_query(
    resource: Resource,
    action: &Action,
    source_context: &Map,
) -> Option<Query> {
    let statements = statements(&notifiers_of(resource, Some(action)), resource, action);
    (!statements.is_empty())
        .then(|| with_dependencies(Query::new(resource), &statements, source_context))
}

/// What each notifier asked for, and the values that were loaded for it.
#[derive(Default)]
pub(super) struct NotifierData(Vec<(Atom, LoadStatement, Map)>);
impl NotifierData {
    /// Takes the values out of a record that was loaded with [`notifier_calculation_query`].
    fn extract(record: &Record, statements: Vec<(&'static dyn Notifier, LoadStatement)>) -> Self {
        let values = |notifier| match record.calculations.get(&key(notifier)) {
            Some(Value::Map(values)) => (**values).clone(),
            _ => Map::new(),
        };
        let data = statements.into_iter().map(|(n, statement)| (n.name(), statement, values(n)));
        NotifierData(data.collect())
    }
    /// The notification as `notifier` should see it.
    pub(super) fn enrich<'a>(
        &self,
        notification: &'a Notification,
        notifier: Atom,
    ) -> Cow<'a, Notification> {
        let Some((_, statement, values)) = self.0.iter().find(|(name, _, _)| *name == notifier)
        else {
            return Cow::Borrowed(notification);
        };
        let mut enriched = notification.clone();
        if let Some(record) = &mut enriched.data {
            place_values(record, values, statement);
        }
        Cow::Owned(enriched)
    }
}

/// Loads what notifiers need, unless the action already did. Problems are only logged.
pub(super) fn load(
    notification: &mut Notification,
    notifiers: &[&'static dyn Notifier],
) -> NotifierData {
    let (Some(resource), Some(action), Some(record)) =
        (notification.resource, notification.action.clone(), &mut notification.data)
    else {
        return NotifierData::default();
    };
    let statements = statements(notifiers, resource, &action);
    if statements.is_empty() {
        return NotifierData::default();
    }
    let preloaded = statements.iter().any(|(n, _)| record.calculations.contains_key(&key(*n)));
    if !preloaded {
        let changeset = notification.changeset.as_deref();
        let context = changeset.map(|c| c.context.clone()).unwrap_or_default();
        let mut query = Query::new(resource);
        query.private.internal = true;
        let query = with_dependencies(query, &statements, &context);
        let mut opts = crate::Opts::new().authorize(false);
        opts.domain = notification.domain.or_else(|| resource.domain());
        opts.tenant = changeset
            .and_then(|c| c.tenant.clone())
            .or_else(|| record.get_metadata("tenant").cloned());
        match crate::load_query(record.clone(), query, opts) {
            Ok(loaded) => *record = loaded,
            Err(error) => {
                crate::config::log(
                    crate::config::LogLevel::Warn,
                    &format!(
                        "Failed to load notification data for {resource:?}.{}: {error}",
                        action.name
                    ),
                );
                return NotifierData::default();
            }
        }
    }
    NotifierData::extract(record, statements)
}
