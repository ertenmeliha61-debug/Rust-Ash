//! `exists` over a temporal resource without a relationship to it.

use super::{TemporalDomain, utc};
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::seed::seed;
use ash::value::Range;

resource! {
    pub TemporalShift, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    temporal { attribute :valid_at }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :worker, :string, public?: true
    }
    actions { defaults [:read] }
}
resource! {
    /// A room is only open while somebody has a shift.
    pub TemporalRoom, domain: TemporalDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    temporal { attribute :valid_at }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :keeper, :string, public?: true
    }
    actions { defaults [:read, :destroy] }
    policies {
        policy action_type(:read) {
            authorize_if expr(exists(TemporalShift, worker == parent(keeper)))
        }
        policy action_type(:destroy) {
            access_type :runtime
            authorize_if expr(exists(TemporalShift, worker == parent(keeper)))
        }
    }
}

#[test]
fn unrelated_records_are_from_the_time_of_the_read() {
    let day = |day: u32| utc(&format!("2020-01-{day:02}T00:00:00Z"));
    seed(TemporalShift, map! { id: 1, worker: "Ann", valid_at: Range::new(day(2), day(4)) }, ())
        .unwrap();
    let room = map! { id: 1, keeper: "Ann", valid_at: Range::new(day(1), Value::Nil) };
    seed(TemporalRoom, room, ()).unwrap();

    let rooms = |at: u32| {
        let found = ash::read(TemporalRoom, opts! { as_of: day(at) }).unwrap().into_records();
        found.len()
    };
    assert_eq!((rooms(1), rooms(2), rooms(3), rooms(4)), (0, 1, 1, 0));

    let open = |at: u32| {
        let all = opts! { authorize: false, as_of: day(at) };
        let room = ash::read_one(TemporalRoom, all).unwrap().unwrap();
        ash::can((&room, "destroy"), Value::Nil, opts! { as_of: day(at) }).unwrap()
    };
    assert_eq!((open(1), open(3), open(5)), (false, true, false));
}
