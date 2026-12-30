//! Filters, sorts, pages and aggregates.

use super::*;
use crate::needs_database;
use crate::support::{create_table, server_version};
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;

/// Compares the results of queries, and makes sure that the comparison says something.
#[derive(Default)]
pub struct Comparison {
    total: usize,
    /// The queries that found some of the records.
    pub selective: usize,
    /// Whether nothing may be refused.
    strict: bool,
    refused: Vec<String>,
}
impl Comparison {
    /// Fails as soon as PostgreSQL refuses a query.
    pub fn without_refusals() -> Self {
        Comparison { strict: true, ..Comparison::default() }
    }
    /// Whether both results are the same. PostgreSQL can refuse a query.
    #[track_caller]
    pub fn check<T>(
        &mut self,
        what: &dyn std::fmt::Debug,
        (ets, postgres): (Result<T>, Result<T>),
        is_same: impl Fn(&T, &T) -> bool,
        difference: impl Fn(&T, &T) -> String,
    ) {
        self.total += 1;
        match (ets, postgres) {
            (Ok(ets), Ok(postgres)) => {
                let is_same = is_same(&ets, &postgres);
                assert!(is_same, "{what:?}\n\n{}", difference(&ets, &postgres));
            }
            (_, Err(error)) if !self.strict && error.to_string().contains("can not translate") => {
                self.refused.push(error.to_string());
            }
            (ets, postgres) => {
                panic!("{what:?}\n\nETS: {:?}\n\nPostgreSQL: {:?}", ets.err(), postgres.err())
            }
        }
    }
    /// Only one query in a hundred may be refused.
    fn finish(self) {
        let (total, refused) = (self.total, self.refused.len());
        assert!(refused * 100 <= total, "{refused} of {total}:\n{}", self.refused.join("\n"));
    }
}

#[test]
fn generated_queries() {
    needs_database!();
    // Before, no collation has both the order and the lowercase of Ash.
    if server_version() < 17 {
        return;
    }
    create_table(PostgresItem);
    let pair = Pair::new(EtsItem, PostgresItem);
    let mut generator = Generator::new(seed());
    pair.fill(&mut generator, 60);

    let mut comparison = Comparison::default();
    for _ in 0..1200 {
        let depth = generator.below(4);
        let filter = generator.condition(depth);
        let (sort, limit) = (generator.sort(), generator.chance(50).then(|| generator.below(20)));
        let offset = if generator.chance(30) { generator.below(10) } else { 0 };
        let query = |resource: Resource| {
            let query = Query::new(resource).filter(filter.clone()).sort(sort.clone());
            query.limit(limit).offset(offset)
        };
        let results = pair.on_both(|resource| Ok(ash::read(query(resource), ())?.into_records()));
        let found = results.0.as_ref().map_or(0, Vec::len);
        comparison.selective += usize::from(found > 0 && found < 50);
        comparison.check(
            &(&filter, &sort, limit, offset),
            results,
            |a, b| same_records(a, b),
            |a, b| difference(a, b),
        );
    }
    assert!(comparison.selective * 2 > comparison.total, "{}", comparison.selective);
    comparison.finish();

    let mut comparison = Comparison::default();
    for _ in 0..200 {
        let (_, kind) = generator.pick(super::generate::FIELDS);
        let expr = generator.expression(kind, 2);
        let order = generator.sort()[0].1;
        let results = pair.on_both(|resource| {
            let query = Query::new(resource).sort((expr.clone(), order)).sort("id");
            Ok(ash::read(query, ())?.into_records())
        });
        comparison.check(
            &(&expr, order),
            results,
            |a, b| same_records(a, b),
            |a, b| difference(a, b),
        );
    }
    comparison.finish();

    let mut comparison = Comparison::default();
    for _ in 0..300 {
        let filter = generator.condition(1);
        let (sort, limit) = (generator.sort(), generator.chance(30).then(|| generator.below(20)));
        let kinds = [
            AggregateKind::Count,
            AggregateKind::Sum,
            AggregateKind::Avg,
            AggregateKind::Min,
            AggregateKind::Max,
            AggregateKind::First,
            AggregateKind::List,
            AggregateKind::Exists,
        ];
        let aggregates: Vec<(AggregateKind, &str, bool, Option<Expr>)> = (0..3)
            .map(|_| {
                let kind = generator.pick(&kinds);
                let field = match kind {
                    AggregateKind::Sum | AggregateKind::Avg => {
                        generator.pick(&["int", "big", "decimal"])
                    }
                    _ => generator.pick(super::generate::FIELDS).0,
                };
                let filter = generator.chance(30).then(|| generator.condition(0));
                let can_be_uniq = matches!(kind, AggregateKind::Count | AggregateKind::List);
                (kind, field, can_be_uniq && generator.chance(50), filter)
            })
            .collect();
        let results = pair.on_both(|resource| {
            let query = Query::new(resource).filter(filter.clone()).sort(sort.clone());
            let names = [atom!("a"), atom!("b"), atom!("c")];
            let specs =
                names.into_iter().zip(&aggregates).map(|(name, (kind, field, uniq, filter))| {
                    let mut opts = AggregateOpts::new().field(*field).uniq(*uniq);
                    opts.filter = filter.clone();
                    (name, kind.clone(), opts)
                });
            ash::aggregate(query.limit(limit), specs.collect(), ())
        });
        let is_same = |ets: &Map, postgres: &Map| {
            ets.iter().zip(postgres.iter()).all(|((_, a), (_, b))| match (a, b) {
                (Value::List(a), Value::List(b)) => {
                    a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_value(a, b))
                }
                // Either of two texts that only differ in their case is the first one.
                (Value::CiString(a), Value::CiString(b)) => a == b,
                (a, b) => same_value(a, b),
            })
        };
        comparison.check(&(&filter, &sort, limit, &aggregates), results, is_same, |a, b| {
            format!("{a:?}\n{b:?}")
        });
    }
    comparison.finish();
}
