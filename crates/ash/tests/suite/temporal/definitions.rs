//! Declaring resources and relationships as temporal.

use super::*;
use crate::stub_data_layer::StubDataLayer;
use ash::data_layer::Feature;
use ash::types;

resource! {
    pub TemporalNote, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    temporal { attribute :valid_at }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :owner_id, :integer, public?: true
    }
    relationships {
        belongs_to :owner, TemporalOwner {
            attribute_type :integer
            source_attribute :owner_id
            temporal_keys {:valid_at, :effective_at}
        }
    }
}
resource! {
    pub TemporalOwner, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    temporal { strategy :context  attribute :effective_at }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    }
    relationships {
        has_many :notes, TemporalNote {
            destination_attribute :owner_id
            temporal_keys {:effective_at, :valid_at}
        }
    }
}
resource! {
    /// Has no period, so only the other side has a key.
    pub TimelessOwner, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    }
    relationships {
        has_many :notes, TemporalNote {
            destination_attribute :owner_id
            temporal_keys {nil, :valid_at}
        }
        has_many :others, TimelessOwner { destination_attribute :id }
    }
}

#[test]
fn a_period_that_is_only_named() {
    let owner = TemporalOwner::resource();
    owner.verify().unwrap();
    assert_eq!(owner.temporal_attribute(), Some(atom!("effective_at")));
    assert!(owner.attribute("valid_at").is_none());
    let period = owner.temporal_period().unwrap();
    assert!(period.type_.is("Ash.Type.Range") && period.generated && !period.public);
    assert!(!period.allow_nil);
    // It is precise, so a version that is shorter than a second is not empty.
    let at = |micros: u32| {
        "2026-01-01T00:00:00Z"
            .parse::<DateTime<Utc>>()
            .unwrap()
            .with_nanosecond(micros * 1000)
            .unwrap()
    };
    let input = map! { lower: at(123_456), upper: at(654_321) };
    let range = types::cast(&period.type_, input.into(), &period.constraints).unwrap();
    assert_eq!(range, Range::new(at(123_456), at(654_321)).into());
}

#[test]
fn resources_without_a_period() {
    let owner = TimelessOwner::resource();
    owner.verify().unwrap();
    assert!(!owner.is_temporal());
    assert!(owner.temporal_period().is_none() && owner.temporal_inner_type().is_none());
    assert!(owner.attribute("valid_at").is_none());
}

#[test]
fn a_declared_period_keeps_its_precision() {
    resource! {
        MicrosecondPeriod, data_layer: Ets;
        temporal { attribute :valid_at }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false
            attribute :valid_at, :range, allow_nil?: false, public?: true, constraints: [
                inner_type: :datetime,
                inner_constraints: [precision: :microsecond],
                lower: [inclusive?: true],
                upper: [inclusive?: false]
            ]
        }
    }
    let period = MicrosecondPeriod::resource().temporal_period().unwrap();
    assert!(period.public && period.generated);
    let instant: DateTime<Utc> = "2026-01-01T00:00:00.123456Z".parse().unwrap();
    let input = map! { lower: instant, upper: () };
    let range = types::cast(&period.type_, input.into(), &period.constraints).unwrap();
    assert_eq!(range, Range::new(instant, ()).into());
}

#[test]
fn declared_periods_are_checked() {
    macro_rules! assert_invalid {
        ($name:ident, [$($constraints:tt)*], $expected:expr) => {{
            resource! {
                $name, data_layer: Ets;
                temporal { attribute :valid_at }
                attributes {
                    attribute :id, :integer, primary_key?: true, allow_nil?: false
                    attribute :valid_at, :range, allow_nil?: false, constraints: [$($constraints)*]
                }
            }
            let error = $name::try_resource().unwrap_err().to_string();
            assert!(error.contains($expected), "expected {:?} in: {error}", $expected);
        }};
    }
    let datetimes = "to be a range over datetimes";
    assert_invalid!(OverDates,
        [inner_type: :date, lower: [inclusive?: true], upper: [inclusive?: false]], datetimes);
    assert_invalid!(OverNaive,
        [inner_type: :naive_datetime, lower: [inclusive?: true], upper: [inclusive?: false]],
        datetimes);
    assert_invalid!(OverIntegers,
        [inner_type: :integer, lower: [inclusive?: true], upper: [inclusive?: false]], datetimes);
    let limit = "bounds, since it is this resource";
    assert_invalid!(LimitedBelow, [
        inner_type: :datetime,
        lower: [inclusive?: true, limit: ~U[2025-07-01 00:00:00Z]], upper: [inclusive?: false]
    ], limit);
    assert_invalid!(LimitedAbove, [
        inner_type: :datetime,
        lower: [inclusive?: true], upper: [inclusive?: false, limit: ~U[2025-07-01 00:00:00Z]]
    ], limit);
    assert_invalid!(Stepped, [
        inner_type: :datetime, lower: [inclusive?: true], upper: [inclusive?: false],
        resolution: (Duration { minute: 5, ..Default::default() })
    ], "not to declare a `resolution:`");
}

#[test]
fn the_data_layer_has_to_support_it() {
    static TIMELESS: StubDataLayer =
        StubDataLayer { name: "Timeless", lacks: |feature| matches!(feature, Feature::Temporal) };
    resource! {
        Unsupported, data_layer: TIMELESS;
        temporal { attribute :valid_at }
        attributes { uuid_primary_key :id }
    }
    let error = Unsupported::resource().verify().unwrap_err().to_string();
    assert!(error.contains("Data layer does not support temporal resources"), "{error}");
}

#[test]
fn relationships_name_the_periods_of_both_sides() {
    let notes = TemporalOwner::resource().relationship("notes").unwrap();
    assert_eq!(notes.temporal_keys, Some((Some(atom!("effective_at")), Some(atom!("valid_at")))));
    assert_eq!(notes.filter, Some(expr!(range_overlaps(parent(effective_at), valid_at))));
    assert_eq!(TimelessOwner::resource().relationship("notes").unwrap().filter, None);
    TemporalNote::resource().verify().unwrap();
    let owner = TemporalNote::resource().relationship("owner").unwrap();
    assert_eq!(owner.temporal_keys, Some((Some(atom!("valid_at")), Some(atom!("effective_at")))));

    resource! {
        Unkeyed, data_layer: Ets;
        attributes { attribute :id, :integer, primary_key?: true, allow_nil?: false }
        relationships { has_many :notes, TemporalNote { destination_attribute :owner_id } }
    }
    let error = Unkeyed::resource().verify().unwrap_err().to_string();
    assert!(error.contains("must set `temporal_keys {nil, :valid_at}`"), "{error}");
}
