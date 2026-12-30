//! `now()`, `ago(..)` and so on are relative to the instant of a read or calculation.

use super::{TemporalDomain, utc};
use ash::UtcDateTime;
use ash::expr::CustomExpression;
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use ash::value::Duration;
use ash::{CalculationContext, Keyword, TypeRef};

/// Returns an attribute, but not with an expression.
struct Copied(&'static str);
impl Calculation for Copied {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        self.0.into()
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(records.iter().map(|record| record.value(self.0)).collect()))
    }
}
/// The instant that the calculation runs at.
struct SeenAsOf;
impl Calculation for SeenAsOf {
    fn calculate(
        &self,
        records: &[Record],
        ctx: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        let shared = ctx.base.source_context.get_atom("shared").cloned().unwrap_or_default();
        let as_of = ctx.base.as_of.clone().map(Value::from).unwrap_or_default();
        assert_eq!(shared.field("as_of"), as_of);
        Ok(Some(vec![as_of; records.len()]))
    }
}
/// A datetime in a number of hours, as a custom expression.
struct HoursLater;
impl CustomExpression for HoursLater {
    fn name(&self) -> Atom {
        atom!("temporal_hours_later")
    }
    fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
        vec![vec![("utc_datetime_usec".into(), kw! {}), ("integer".into(), kw! {})]]
    }
    fn expression(&self, _: Atom, arguments: &[Expr]) -> Option<Expr> {
        let [at, hours] = arguments else { return None };
        Some(expr!(fragment(hours_later, ^at, ^hours)))
    }
}
fn hours_later(args: &[Value]) -> Value {
    match (&args[0], args[1].as_int()) {
        (Value::DateTime(at), Some(hours)) => {
            (*at + jiff::SignedDuration::from_hours(hours as i64)).into()
        }
        _ => Value::Nil,
    }
}
resource! {
    pub TemporalEvent, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :days, :integer, public?: true
        attribute :dur, :duration, public?: true
    }
    calculations {
        calculate :current_time, :utc_datetime_usec, expr(now())
        calculate :current_date, :date, expr(today())
        calculate :day_ago, :utc_datetime_usec, expr(ago(1, :day))
        calculate :now_for_row, :utc_datetime_usec, expr(if is_nil(days) { now() } else { now() })
        calculate :days_ago, :utc_datetime_usec, expr(ago(days, :day))
        calculate :dur_ago, :utc_datetime_usec, expr(ago(dur))
        calculate :dur_from_now, :utc_datetime_usec, expr(from_now(dur))
        calculate :seen_as_of, :utc_datetime_usec, SeenAsOf
        calculate :copied_days, :integer, (Copied("days"))
        calculate :now_at_runtime, :utc_datetime_usec,
            expr(if is_nil(copied_days) { now() } else { now() })
        calculate :day_ago_at_runtime, :utc_datetime_usec,
            expr(if is_nil(copied_days) { now() } else { ago(1, :day) })
        calculate :days_ago_at_runtime, :utc_datetime_usec, expr(ago(copied_days, :day))
        calculate :later, :utc_datetime_usec, expr(temporal_hours_later(now(), days))
        calculate :later_date, :date, expr(type(temporal_hours_later(now(), 24 * days), :date))
        calculate :later_at_runtime, :utc_datetime_usec,
            expr(temporal_hours_later(now(), copied_days))
    }
}

fn as_of() -> UtcDateTime {
    utc("2026-06-16T02:00:00Z")
}
fn day_before() -> UtcDateTime {
    utc("2026-06-15T02:00:00Z")
}
fn event() -> Record {
    let dur = Duration { hour: 2, minute: 30, ..Default::default() };
    ash::create_input(TemporalEvent::resource(), map! { days: 1, dur: dur }, ()).unwrap()
}
fn loaded(name: &str, as_of: UtcDateTime) -> UtcDateTime {
    let query = TemporalEvent::query().load(name).as_of(as_of);
    ash::read_one(query, ()).unwrap().unwrap().get_as(name).unwrap()
}

/// The arguments of a custom expression are relative to the instant too.
#[test]
fn in_custom_expressions() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        ash::config::update(|config| config.custom_expressions.push(&HoursLater));
    });
    let event = event();
    let later = || utc("2026-06-16T03:00:00Z");
    for filter in [expr!(temporal_hours_later(now(), days) == ^later()), expr!(later == ^later())] {
        let query = TemporalEvent::query().filter(filter).as_of(as_of());
        assert_eq!(ash::read(query, ()).unwrap().len(), 1);
    }
    for name in ["later", "later_at_runtime"] {
        assert_eq!(loaded(name, as_of()), later());
        let opts = opts! { as_of: as_of(), record: event.clone() };
        assert_eq!(ash::calculate(TemporalEvent::resource(), name, opts).unwrap(), later().into());
    }
    let query = TemporalEvent::query().load("later_date").as_of(as_of());
    let tomorrow = as_of().date().tomorrow().unwrap();
    assert_eq!(ash::read_one(query, ()).unwrap().unwrap()["later_date"], tomorrow.into());
    let opts = opts! { as_of: as_of(), refs: map! { days: 1 } };
    assert_eq!(ash::calculate(TemporalEvent::resource(), "later", opts).unwrap(), later().into());
}

#[test]
fn in_filters() {
    event();
    let hour = Duration { hour: 1, ..Default::default() };
    for filter in [
        expr!(now() == ^as_of()),
        expr!(now_for_row == ^as_of()),
        expr!(ago(days, :day) == ^day_before()
            and from_now(days, :day) == ^utc("2026-06-17T02:00:00Z")),
        expr!(ago(^hour) == ^utc("2026-06-16T01:00:00Z") and not is_nil(days)),
        expr!(from_now(^hour) == ^utc("2026-06-16T03:00:00Z") and not is_nil(days)),
        expr!(ago(dur) == ^utc("2026-06-15T23:30:00Z")
            and from_now(dur) == ^utc("2026-06-16T04:30:00Z")),
    ] {
        let query = TemporalEvent::query().filter(filter.clone());
        assert_eq!(ash::read(query.clone(), ()).unwrap().len(), 0, "{filter:?}");
        assert_eq!(ash::read(query.as_of(as_of()), ()).unwrap().len(), 1, "{filter:?}");
    }
}

#[test]
fn in_loaded_calculations() {
    event();
    assert_eq!(loaded("now_for_row", as_of()), as_of());
    assert_eq!(loaded("days_ago", as_of()), day_before());
    assert_eq!(loaded("dur_ago", as_of()), utc("2026-06-15T23:30:00Z"));
    assert_eq!(loaded("dur_from_now", as_of()), utc("2026-06-16T04:30:00Z"));
    assert_eq!(loaded("seen_as_of", as_of()), as_of());
}

#[test]
fn in_expressions_that_run_in_memory() {
    event();
    let precise = utc("2026-06-16T02:00:00.123456Z");
    assert_eq!(loaded("now_at_runtime", precise), precise);
    assert_eq!(loaded("day_ago_at_runtime", precise), utc("2026-06-15T02:00:00.123456Z"));
    let days_ago = loaded("days_ago_at_runtime", precise);
    assert_eq!(days_ago.as_second(), day_before().as_second());
    let event = ash::read_one(TemporalEvent::query().load("now_at_runtime"), ()).unwrap().unwrap();
    let now: UtcDateTime = event.get_as("now_at_runtime").unwrap();
    assert!(UtcDateTime::now().duration_since(now).as_secs().abs() < 5);
}

mod calculated_on_their_own {
    use super::*;

    fn calculate(name: &str, opts: Opts) -> Value {
        ash::calculate(TemporalEvent::resource(), name, opts).unwrap()
    }

    #[test]
    fn without_a_record() {
        let at = || opts! { as_of: as_of() };
        assert_eq!(calculate("current_time", at()), as_of().into());
        assert_eq!(calculate("current_date", at()), as_of().date().into());
        assert_eq!(calculate("day_ago", at()), day_before().into());
        assert_eq!(calculate("days_ago", at().refs(map! { days: 1 })), day_before().into());
        assert_eq!(calculate("seen_as_of", at()), as_of().into());
        assert_eq!(calculate("current_time", at().use_data_layer(true)), as_of().into());
        assert_eq!(calculate("day_ago", at().use_data_layer(true)), day_before().into());
    }

    #[test]
    fn with_a_record() {
        let event = event();
        let at = || opts! { as_of: as_of(), record: event.clone() };
        assert_eq!(calculate("current_time", at()), as_of().into());
        for opts in [at(), at().reuse_values(false)] {
            assert_eq!(calculate("days_ago", opts), day_before().into());
        }
        assert_eq!(calculate("days_ago_at_runtime", at()), day_before().into());
        assert_eq!(calculate("seen_as_of", at()), as_of().into());
        let unsaved = Record::build(TemporalEvent::resource(), map! { days: 1 });
        let opts = opts! { as_of: as_of(), record: unsaved };
        assert_eq!(calculate("days_ago", opts), day_before().into());
    }

    #[test]
    fn records_know_their_instant() {
        let read_at = |instant: UtcDateTime| event().with_metadata(map! { as_of: instant });
        let opts = opts! { record: read_at(as_of()) };
        assert_eq!(calculate("current_time", opts), as_of().into());
        let opts = opts! { record: read_at(day_before()), as_of: as_of() };
        assert_eq!(calculate("current_time", opts), as_of().into());
    }

    #[test]
    fn at_the_current_time() {
        for opts in [opts! {}, opts! { as_of: ash::AsOf::Now }, opts! { record: event() }] {
            let before = UtcDateTime::now();
            let now = calculate("current_time", opts);
            assert!(now >= before.into() && now <= UtcDateTime::now().into());
        }
    }
}
