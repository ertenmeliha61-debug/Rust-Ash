//! `Debug` output of queries, like Elixir's `inspect/1`.

use super::*;
use crate::process::with_stack;
use crate::sort::SortItem;
use std::fmt::{self, Debug};

/// `%{a: 1}`
fn map(entries: Vec<(&Value, String)>) -> String {
    let has_names = entries.iter().all(|(name, _)| matches!(name, Value::Atom(_)));
    let entries: Vec<String> = entries
        .into_iter()
        .map(|(name, value)| match name {
            Value::Atom(name) if has_names => format!("{name}: {value}"),
            name => format!("{name:?} => {value}"),
        })
        .collect();
    format!("%{{{}}}", entries.join(", "))
}
/// `[title: :asc]`
fn sort(sort: &Sort) -> String {
    let is_name = |item: &SortItem| match &item.field {
        RefField::Name(_) | RefField::Attribute(_) => true,
        RefField::Aggregate(aggregate) => aggregate.agg_name.is_some(),
        RefField::Calculation(_) => false,
    };
    let field = |item: &SortItem| match &item.field {
        _ if is_name(item) => item.field.name().to_string(),
        RefField::Name(name) => name.to_string(),
        RefField::Attribute(attribute) => attribute.name.to_string(),
        RefField::Calculation(calculation) => format!("{calculation:?}"),
        RefField::Aggregate(aggregate) => format!("{aggregate:?}"),
    };
    let items: Vec<String> = if sort.iter().all(is_name) {
        sort.iter().map(|item| format!("{}: :{}", field(item), item.order.as_str())).collect()
    } else {
        let name = |item: &SortItem| {
            if is_name(item) { format!(":{}", field(item)) } else { field(item) }
        };
        sort.iter().map(|item| format!("{{{}, :{}}}", name(item), item.order.as_str())).collect()
    };
    format!("[{}]", items.join(", "))
}
/// Names of calculations that were only added because others depend on them.
pub(crate) fn is_internal(name: &Value) -> bool {
    let first = name.as_tuple().and_then(|parts| parts.first()).and_then(Value::as_atom);
    first.is_some_and(|first| first == "__calc_dep__" || first == "__ash_runtime_sort__")
}

pub(super) fn inspect(query: &Query, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut parts = vec![format!("resource: {:?}", query.resource)];
    let mut add = |name: &str, value: String| parts.push(format!("{name}: {value}"));

    if let Some(action) = &query.action {
        add("action", format!("{:?}", action.name));
    }
    if query.tenant.is_some() {
        add("tenant", format!("{:?}", query.to_tenant.as_ref().unwrap_or(&Value::Nil)));
    }
    if let Some(action) = &query.action {
        let mut arguments = Map::new();
        for argument in &action.arguments {
            if let Some(value) = query.fetch_argument(argument.name) {
                let redact = argument.sensitive && !crate::config::show_sensitive();
                let value = if redact { Value::str("**redacted**") } else { value };
                arguments.put(argument.name, value);
            }
        }
        if !arguments.is_empty() {
            add("arguments", format!("{arguments:?}"));
        }
    }
    if !query.combination_of.is_empty() {
        let combinations: Vec<String> =
            query.combination_of.iter().map(|c| c.inspect_in_query()).collect();
        add("combination_of", format!("[{}]", combinations.join(", ")));
    }
    if let Some(filter) = &query.filter {
        add("filter", format!("{filter:?}"));
    }
    if !query.sort.is_empty() {
        add("sort", sort(&query.sort));
    }
    if !query.distinct_sort.is_empty() {
        add("distinct_sort", sort(&query.distinct_sort));
    }
    if let Some(limit) = query.limit {
        add("limit", limit.to_string());
    }
    if query.offset != 0 {
        add("offset", query.offset.to_string());
    }

    let mut loads: Vec<(Atom, String)> = vec![];
    for (name, nested) in &query.load {
        // Loads contain others, to any depth.
        let show = |query: &Query| with_stack(|| format!("{query:?}"));
        let nested = nested.as_deref().map_or("[]".to_string(), show);
        loads.push((*name, nested));
    }
    for (name, load) in &query.load_through.attribute {
        loads.push((*name, format!("{:?}", load.to_value())));
    }
    if !loads.is_empty() {
        let loads: Vec<String> =
            loads.into_iter().map(|(name, load)| format!("{name}: {load}")).collect();
        add("load", format!("[{}]", loads.join(", ")));
    }
    if !query.aggregates.is_empty() {
        let entries = query.aggregates.iter().map(|(name, a)| (name, format!("{a:?}")));
        add("aggregates", map(entries.collect()));
    }
    let calculations: Vec<(&Value, String)> = query
        .calculations
        .iter()
        .filter(|(name, _)| !is_internal(name))
        .map(|(name, calculation)| {
            let calculation = match query.load_through.calculation.get(name) {
                Some(load) => format!("{{{calculation:?}, {:?}}}", load.to_value()),
                None => format!("{calculation:?}"),
            };
            (name, calculation)
        })
        .collect();
    if !calculations.is_empty() {
        add("calculations", map(calculations));
    }
    if !query.errors.is_empty() {
        add("errors", format!("{:?}", query.errors));
    }
    if let Some(select) = query.select.as_ref().filter(|select| !select.is_empty()) {
        add("select", format!("{select:?}"));
    }
    if let Some(distinct) = query.distinct.as_ref().filter(|distinct| !distinct.is_empty()) {
        add("distinct", sort(distinct));
    }
    match &query.lock {
        Some(LockType::ForUpdate) => add("lock", ":for_update".into()),
        Some(LockType::Custom(lock)) => add("lock", format!("{lock:?}")),
        None => {}
    }
    if let Some(page) = &query.page {
        add("page", format!("{:?}", page.to_value()));
    }
    write!(f, "#Ash.Query<{}>", parts.join(", "))
}

impl Combination {
    fn inspect_parts(&self) -> String {
        let mut parts = vec![];
        if let Some(filter) = &self.filter {
            parts.push(format!("filter: {filter:?}"));
        }
        if let Some(sort) = &self.sort {
            parts.push(format!("sort: {:?}", sort.0));
        }
        if let Some(offset) = self.offset {
            parts.push(format!("offset: {offset}"));
        }
        if let Some(limit) = self.limit {
            parts.push(format!("limit: {limit}"));
        }
        if let Some(select) = &self.select {
            parts.push(format!("select: {select:?}"));
        }
        if !self.calculations.is_empty() {
            let entries: Vec<String> =
                self.calculations.iter().map(|(name, c)| format!("{name}: {c:?}")).collect();
            parts.push(format!("calculations: %{{{}}}", entries.join(", ")));
        }
        parts.join(", ")
    }
    fn inspect_in_query(&self) -> String {
        match self.type_ {
            CombinationType::Base => format!("{self:?}"),
            type_ => format!("{} {self:?}", type_.as_str()),
        }
    }
}
impl Debug for Combination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#Ash.Query.Combination<{}>", self.inspect_parts())
    }
}
