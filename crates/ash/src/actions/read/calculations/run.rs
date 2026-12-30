//! Running calculations in memory.

use super::rewrites::{all_rewrites, rewrite_records};
use crate::actions::read::fields::Slot;
use crate::data_layer::{self, Feature};
use crate::query::QueryCalculation;
use crate::tracer::{self, SpanType, telemetry};
use crate::{
    AshError, CalculationContext, Map, Opts, Query, Record, Resource, Result, Value, atom,
};
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::thread;

/// Loads on the values of a calculation, for the ones that depend on it.
pub type LoadThrough<'a> = &'a mut dyn FnMut(Vec<Record>, &QueryCalculation) -> Result<Vec<Record>>;

/// Runs calculations on records, each one after everything that it depends on. `done` are the ones
/// that the data layer already did.
pub fn run(
    mut records: Vec<Record>,
    query: &Query,
    calculations: &[QueryCalculation],
    done: &[QueryCalculation],
    opts: &Opts,
    load_through: LoadThrough<'_>,
) -> Result<Vec<Record>> {
    if records.is_empty() || calculations.is_empty() {
        return Ok(records);
    }
    let dependencies = &query.private.read.calculation_dependencies;
    let mut done: HashSet<&Value> = done.iter().map(|calculation| &calculation.name).collect();
    // Dependencies that are not part of this run can not be waited for.
    let known: HashSet<&Value> = calculations.iter().map(|c| &c.name).chain(done.clone()).collect();
    let mut remaining: Vec<&QueryCalculation> = calculations.iter().collect();
    while !remaining.is_empty() {
        let is_ready = |calculation: &&QueryCalculation| {
            dependencies.get(&calculation.name).is_none_or(|names| {
                names.iter().all(|name| done.contains(name) || !known.contains(name))
            })
        };
        let (ready, later): (Vec<_>, Vec<_>) = remaining.into_iter().partition(is_ready);
        if ready.is_empty() {
            let names: Vec<String> = later.iter().map(|c| format!("* {c:?}")).collect();
            return Err(AshError::framework(format!(
                "Circular calculation dependency detected. Remaining calculations\n\n{}\n",
                names.join("\n\n")
            )));
        }
        let results = run_independent(&records, query, &ready, opts)?;
        for (calculation, values) in ready.iter().zip(results) {
            attach(&mut records, calculation, values)?;
            let nested = query.load_through.calculation.get(&calculation.name);
            if !later.is_empty() && nested.is_some_and(|nested| !nested.is_empty()) {
                records = load_through(records, calculation)?;
            }
        }
        done.extend(ready.iter().map(|calculation| &calculation.name));
        remaining = later;
    }
    Ok(records)
}

/// Runs calculations that do not depend on each other, at the same time when that is worth it. Then
/// all of them are run to the end, and the first error is returned, even if another one panicked.
fn run_independent(
    records: &[Record],
    query: &Query,
    calculations: &[&QueryCalculation],
    opts: &Opts,
) -> Result<Vec<Option<Vec<Value>>>> {
    let is_async = data_layer::can(query.resource, Feature::AsyncEngine)
        && calculations.iter().filter(|c| c.async_ || may_be_slow(c)).count() > 1;
    if !is_async {
        return calculations.iter().map(|c| run_one(records, query, c)).collect();
    }
    let jobs = calculations
        .iter()
        .map(|calculation| {
            let run = move || run_one(records, query, calculation);
            Box::new(move || catch_unwind(AssertUnwindSafe(run)))
                as Box<dyn FnOnce() -> thread::Result<Result<Option<Vec<Value>>>> + Send + '_>
        })
        .collect();
    let mut first_panic = None;
    let mut values = Vec::with_capacity(calculations.len());
    for result in crate::process::run_all(jobs, opts.max_concurrency, &query.private.tracer) {
        match result {
            Ok(result) => values.push(result?),
            Err(panic) => first_panic = first_panic.or(Some(panic)),
        }
    }
    match first_panic {
        Some(panic) => resume_unwind(panic),
        None => Ok(values),
    }
}
/// Starting a thread takes longer than what most built in calculations do.
fn may_be_slow(calculation: &QueryCalculation) -> bool {
    let name = calculation.module.name();
    match name.strip_prefix("Ash.Resource.Calculation.") {
        Some(name) => matches!(name, "LoadRelationship" | "LoadAttribute" | "Function"),
        None => true,
    }
}

fn run_one(
    records: &[Record],
    query: &Query,
    calculation: &QueryCalculation,
) -> Result<Option<Vec<Value>>> {
    let mut context = calculation.context.clone();
    context.base.domain = query.domain;
    context.base.as_of = context.base.as_of.or_else(|| query.as_of.clone());
    context.resource = Some(query.resource);
    let rewrites = all_rewrites(query, calculation);
    let calculate = |records: &[Record]| {
        with_trace(query.resource, &calculation.name, &context, || {
            calculation.module.calculate(records, &context)
        })
    };
    if rewrites.is_empty() {
        calculate(records)
    } else {
        calculate(&rewrite_records(&rewrites, records.to_vec()))
    }
}

/// Runs a calculation in a span and a telemetry event.
pub(super) fn with_trace<T>(
    resource: Resource,
    name: &Value,
    context: &CalculationContext,
    f: impl FnOnce() -> T,
) -> T {
    let name = || match name {
        Value::Atom(name) => name.to_string(),
        other => format!("{other:?}")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '?'))
            .collect(),
    };
    let metadata = || {
        Map::new()
            .with(atom!("resource"), resource)
            .with(atom!("resource_short_name"), resource.short_name())
            .with(atom!("calculation"), name())
            .with(atom!("actor"), context.base.actor.clone())
            .with(atom!("tenant"), context.base.tenant.clone())
            .with(atom!("authorize?"), context.base.authorize)
    };
    tracer::span(
        &context.base.tracer,
        SpanType::Calculate,
        || format!("{}:calculation:{}", resource.short_name(), name()),
        metadata,
        || telemetry::span(&["ash", "calculation"], metadata, f),
    )
}

/// Stores the results of a calculation. Unknown results become `nil`.
fn attach(
    records: &mut [Record],
    calculation: &QueryCalculation,
    values: Option<Vec<Value>>,
) -> Result<()> {
    let slot = Slot::of(calculation);
    let Some(values) = values else {
        records.iter_mut().for_each(|record| slot.put(record, Value::Nil));
        return Ok(());
    };
    if values.len() != records.len() {
        return Err(AshError::framework(format!(
            "Invalid return from calculation {:?}: expected {} values, got {}",
            calculation.name,
            records.len(),
            values.len()
        )));
    }
    for (record, value) in records.iter_mut().zip(values) {
        if value.is_not_loaded() {
            return Err(AshError::framework(format!(
                "Invalid return from calculation, expected a value, got `%Ash.NotLoaded{{}}`\n\n\
                 Calculation: {:?}\nRecord: {record:?}\n",
                calculation.name
            )));
        }
        slot.put(record, value);
    }
    Ok(())
}
