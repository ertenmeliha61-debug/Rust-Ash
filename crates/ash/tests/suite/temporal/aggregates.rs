//! Aggregates of queries at an instant.

use super::{TemporalDomain, utc};
use ash::CalculationContext;
use ash::prelude::*;
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;
use ash::sort::SortOrder;

resource! {
    pub TemporalShow, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :starts_at, :utc_datetime_usec, public?: true
    }
    calculations {
        calculate :seen_as_of, :utc_datetime_usec, |shows, context: &CalculationContext| {
            Ok(vec![context.base.as_of.clone().map(Value::from).into(); shows.len()])
        }
    }
}
fn setup() {
    for (name, at) in [("morning", "2026-06-15T08:00:00Z"), ("evening", "2026-06-15T18:00:00Z")] {
        let input = map! { name: name, starts_at: utc(at) };
        ash::create_input(TemporalShow::resource(), input, ()).unwrap();
    }
}
fn as_of() -> chrono::DateTime<chrono::Utc> {
    utc("2026-06-15T20:00:00Z")
}

#[test]
fn filters_are_relative_to_the_instant() {
    setup();
    let last_day = || TemporalShow::query().filter(expr!(starts_at >= ago(1, :day)));
    assert_eq!(ash::count(last_day(), ()).unwrap(), 0);
    assert!(!ash::exists(last_day(), ()).unwrap());
    assert_eq!(ash::count(last_day().as_of(as_of()), ()).unwrap(), 2);
    assert_eq!(ash::count(last_day(), opts! { as_of: as_of() }).unwrap(), 2);
    assert!(ash::exists(last_day().as_of(as_of()), ()).unwrap());
    let last = ash::max(last_day().as_of(as_of()), "starts_at", ()).unwrap();
    assert_eq!(last, utc("2026-06-15T18:00:00Z").into());
    let later = utc("2026-07-01T00:00:00Z");
    for filter in [expr!(now() < ^later), expr!(from_now(1, :day) < ^later)] {
        let query = TemporalShow::query().filter(filter).as_of(as_of());
        assert_eq!(ash::count(query, ()).unwrap(), 2);
    }

    let own = AggregateOpts { query: Some(Box::new(last_day())), ..Default::default() };
    let recent = vec![(atom!("recent"), AggregateKind::Count, own)];
    let query = TemporalShow::query().as_of(as_of());
    assert_eq!(ash::aggregate(query, recent, ()).unwrap(), map! { recent: 2 });
}

#[test]
fn sorts_are_relative_to_the_instant() {
    setup();
    let recent =
        ash::expr::calc(expr!(starts_at >= ago(8, :hour)), Some("boolean".into())).unwrap();
    let query =
        TemporalShow::query().sort([(recent, SortOrder::Desc)]).sort([("name", SortOrder::Desc)]);
    assert_eq!(ash::first(query.clone(), "name", ()).unwrap(), "morning".into());
    assert_eq!(ash::first(query.as_of(as_of()), "name", ()).unwrap(), "evening".into());
}

#[test]
fn fields_are_loaded_at_the_instant() {
    setup();
    let query = TemporalShow::query();
    assert_eq!(ash::max(query.clone(), "seen_as_of", ()).unwrap(), Value::Nil);
    assert_eq!(ash::max(query.as_of(as_of()), "seen_as_of", ()).unwrap(), as_of().into());
}
