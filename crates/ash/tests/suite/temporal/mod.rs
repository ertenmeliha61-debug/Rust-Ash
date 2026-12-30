//! Temporal resources: resolving `as_of`, and functions of the current time.

mod aggregates;
mod definitions;
mod options;
mod recorded_at;
mod relative_time;
mod unrelated_exists;

use ash::data_layer::ets::Ets;
use ash::expr::Expr;
use ash::prelude::*;
use ash::temporal::{self, AsOf};
use ash::value::{Bounds, Duration, Range, iso8601};
use chrono::{DateTime, Timelike, Utc};

domain! {
    pub TemporalDomain;
    resources { allow_unregistered? true }
}

resource! {
    /// The precision of the period is seconds, so writes are cast to whole seconds.
    pub TemporalVersioned, domain: TemporalDomain, data_layer: Ets;

    ets { private? true }
    temporal { attribute :valid_at }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :days, :integer, public?: true
        attribute :dur, :duration, public?: true
        attribute :valid_at, :range {
            allow_nil? false
            constraints [
                inner_type: :utc_datetime,
                lower: [inclusive?: true],
                upper: [inclusive?: false],
            ]
        }
    }
    actions { defaults [:read, :destroy] }
}
resource! {
    pub TemporalPlain, domain: TemporalDomain, data_layer: Ets;

    attributes { uuid_primary_key :id }
}

fn utc(text: &str) -> DateTime<Utc> {
    iso8601::parse_datetime(text).unwrap()
}
fn instant() -> DateTime<Utc> {
    utc("2020-06-15T12:30:45.123456Z")
}
fn whole_second() -> DateTime<Utc> {
    utc("2020-06-15T12:30:45Z")
}
fn versioned() -> Resource {
    TemporalVersioned::resource()
}

mod writes {
    use super::*;

    #[test]
    fn only_writes_take_ranges() {
        let range = Range::new(instant(), Value::Nil);
        assert_eq!(AsOf::from(range.clone()).write_instant(), Some(instant().into()));
        let error = AsOf::from(range).read_instant().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AsOfNotAnInstant);
        assert_eq!(AsOf::from(instant()).read_instant().unwrap(), instant());
        assert_eq!(AsOf::from(instant()).write_instant(), Some(instant().into()));
        let before = temporal::utc_now();
        assert!(AsOf::Now.read_instant().unwrap() >= before);
        assert!(AsOf::Now.write_instant().unwrap() >= Value::from(before));
        assert_eq!(AsOf::from(Range::new((), instant())).write_instant(), None);
    }

    #[test]
    fn keep_their_range_and_share_the_instant() {
        let later = utc("2021-01-01T00:00:00Z");
        let changeset = Changeset::new(versioned()).as_of(Range::new(instant(), later));
        assert_eq!(changeset.as_of, Some(Range::new(whole_second(), later).into()));
        let shared =
            Value::from(&changeset.context).get_path(&["shared", "as_of"].map(Value::atom));
        assert_eq!(shared, whole_second().into());
    }

    #[test]
    fn instants_have_the_precision_of_the_period() {
        let write = |as_of: AsOf| temporal::write_instant(versioned(), &as_of);
        assert_eq!(write(instant().into()), Some(whole_second().into()));
        let Some(Value::DateTime(now)) = write(AsOf::Now) else { panic!("not an instant") };
        assert_eq!(now.nanosecond(), 0);
        assert_eq!(write(AsOf::Value("2020-06-15".into())), None);
        assert_eq!(write(AsOf::Value(Value::Nil)), None);
        assert_eq!(temporal::write_instant(TemporalPlain::resource(), &AsOf::Now), None);
    }

    #[test]
    fn periods_start_at_the_instant_and_have_no_end() {
        let write = |as_of: AsOf| temporal::write_period(versioned(), &as_of);
        assert_eq!(write(instant().into()), Some(Range::new(whole_second(), ())));
        assert_eq!(write(AsOf::Value(Value::Nil)), None);
        let bound = write(Range::new(Value::atom("now"), ()).into()).unwrap();
        let bare = write(AsOf::Now).unwrap();
        assert!(bound.lower <= bare.lower && bound.upper.is_none());
        let portion = Range::new(instant(), "2021-01-01T00:00:00Z");
        let expected = Range::new(whole_second(), utc("2021-01-01T00:00:00Z"));
        assert_eq!(write(portion.into()), Some(expected));
    }

    #[test]
    fn casting() {
        let cast = |resource, as_of: AsOf| temporal::cast_write_as_of(resource, as_of);
        assert_eq!(cast(versioned(), instant().into()), whole_second().into());
        assert_eq!(cast(TemporalPlain::resource(), instant().into()), instant().into());
        let AsOf::Instant(now) = cast(versioned(), AsOf::Now) else { panic!("not an instant") };
        assert_eq!(now.nanosecond(), 0);
        let changeset = Changeset::new(versioned()).as_of(instant());
        assert_eq!(changeset.as_of, Some(whole_second().into()));
        let invalid = AsOf::Value("nope".into());
        assert_eq!(cast(versioned(), invalid.clone()), invalid);
    }

    #[test]
    fn refusals_say_why() {
        let check = |as_of: AsOf| temporal::check_write_as_of(versioned(), as_of);
        assert_eq!(check(instant().into()).unwrap(), whole_second().into());
        let error = check(AsOf::Value("nope".into())).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidAsOf);
        assert!(error.message_text().contains("an `as_of` is an instant of the resource's period"));
        let later = utc("2021-01-01T00:00:00Z");
        let inclusive = Range::new(instant(), later).with_bounds(Bounds::Inclusive);
        let error = check(inclusive.clone().into()).unwrap_err().message_text();
        assert!(error.contains("bound must be \"exclusive\""), "{error}");
        let inverted = Range::new(later, instant());
        let error = check(inverted.into()).unwrap_err().message_text();
        assert!(error.contains("range lower bound must not be greater"), "{error}");
        let anything = temporal::check_write_as_of(TemporalPlain::resource(), inclusive.into());
        assert!(anything.is_ok());
    }
}

mod anchoring {
    use super::*;
    use ash::filter::{HydrateContext, hydrate_refs};

    fn hydrate(expr: Expr) -> Expr {
        hydrate_refs(&expr, &HydrateContext::new(versioned())).unwrap()
    }
    fn anchor(expr: Expr) -> Expr {
        temporal::anchor_relative_time(&hydrate(expr), Some(instant())).unwrap()
    }

    #[test]
    fn functions_without_references_become_values() {
        let two_hours = Duration::of(2, "hour").unwrap();
        for (expr, expected) in [
            (expr!(now()), Expr::from(instant())),
            (expr!(today()), instant().date_naive().into()),
            (expr!(ago(1, :day)), utc("2020-06-14T12:30:45.123456Z").into()),
            (expr!(from_now(1, :day)), utc("2020-06-16T12:30:45.123456Z").into()),
            (expr!(ago(^two_hours)), utc("2020-06-15T10:30:45.123456Z").into()),
            (expr!(from_now(^two_hours)), utc("2020-06-15T14:30:45.123456Z").into()),
        ] {
            assert_eq!(anchor(expr.clone()), expected, "{expr:?}");
        }
    }

    #[test]
    fn functions_with_references_become_datetime_add() {
        let instant = "~U[2020-06-15 12:30:45.123456Z]";
        for (expr, expected) in [
            (expr!(ago(days, :day)), format!("datetime_add({instant}, -(days), :day)")),
            (expr!(from_now(days, :day)), format!("datetime_add({instant}, days, :day)")),
            (expr!(ago(dur)), format!("datetime_add({instant}, -(dur))")),
            (expr!(from_now(dur)), format!("datetime_add({instant}, dur)")),
        ] {
            let anchored = anchor(expr);
            assert_eq!(format!("{anchored:?}"), expected);
            assert!(matches!(anchored, Expr::Function(_)));
        }
    }

    #[test]
    fn other_expressions_are_left_alone() {
        let now = hydrate(expr!(now()));
        assert_eq!(temporal::anchor_relative_time(&now, None).unwrap(), now);
        assert_eq!(anchor(expr!(days)), hydrate(expr!(days)));
    }

    #[test]
    fn recognition() {
        for expr in [expr!(now()), expr!(today()), expr!(ago(days, :day)), expr!(from_now(dur))] {
            assert!(temporal::is_relative_time_function(&hydrate(expr)));
        }
        assert!(!temporal::is_relative_time_function(&hydrate(expr!(days))));
        assert!(!temporal::is_relative_time_function(&instant().into()));
    }
}
