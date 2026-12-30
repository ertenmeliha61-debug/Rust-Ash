//! The `as_of` option of functions, and what it does to policies and defaults.

use super::{TemporalDomain, instant, utc};
use crate::support::{assert_error, see, seen};
use ash::AsOf;
use ash::can::CanOutcome;
use ash::prelude::*;
use chrono::{DateTime, Utc};

resource! {
    pub TemporalThing, domain: TemporalDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        read :capture_as_of {
            prepare |query, context| {
                assert_eq!(context.as_of, query.as_of);
                see(format!("{:?}", query.as_of));
                query
            }
        }
        action :reveal_as_of, :utc_datetime_usec {
            run |_, context| Ok(context.as_of.clone().map(Value::from))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        create_timestamp :inserted_at
    }
    code_interface { define :reveal_as_of  define :capture_as_of }
}
resource! {
    pub TemporalGated, domain: TemporalDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    policies {
        policy action_type(:read) { authorize_if expr(now() < ^utc("2026-03-01T00:00:00Z")) }
    }
}

fn thing() -> Record {
    ash::create_input(TemporalThing::resource(), map! { name: "a" }, ()).unwrap()
}

#[test]
fn reads() {
    let thing = thing();
    let opts = || opts! { action: "capture_as_of", as_of: instant() };
    seen();
    let expected = vec![format!("{:?}", Some(AsOf::Instant(instant())))];
    ash::read(TemporalThing::query(), opts()).unwrap();
    assert_eq!(seen(), expected);
    ash::get(TemporalThing::resource(), thing.value("id"), opts()).unwrap();
    assert_eq!(seen(), expected);
    TemporalThing::capture_as_of((), opts! { as_of: instant() }).unwrap();
    assert_eq!(seen(), expected);
}

#[test]
fn generic_actions() {
    let input =
        |opts: Opts| ActionInput::for_action(TemporalThing::resource(), "reveal_as_of", (), opts);
    let at = || opts! { as_of: instant() };
    assert_eq!(ash::run_action(input(opts! {}), at()).unwrap(), instant().into());
    assert_eq!(ash::run_action(input(at()), ()).unwrap(), instant().into());
    assert_eq!(TemporalThing::reveal_as_of((), at()).unwrap(), instant().into());
}

#[test]
fn defaults_of_timestamps() {
    let created = ash::create_input(TemporalThing::resource(), map! {}, opts! { as_of: instant() });
    assert_eq!(created.unwrap()["inserted_at"], instant().into());
    let before = Utc::now();
    assert!(thing().get_as::<DateTime<Utc>>("inserted_at").unwrap() >= before);
}

mod policies {
    use super::*;

    fn early() -> DateTime<Utc> {
        utc("2026-01-15T00:00:00Z")
    }
    fn late() -> DateTime<Utc> {
        utc("2026-05-01T00:00:00Z")
    }

    #[test]
    fn are_evaluated_at_the_instant() {
        let trusted = opts! { authorize: false };
        ash::create_input(TemporalGated::resource(), map! { name: "x" }, trusted).unwrap();
        let read = |as_of: DateTime<Utc>| {
            let opts = opts! { actor: map! { id: 1 }, as_of: as_of };
            let query = TemporalGated::query().for_read("read", (), opts);
            ash::read(query, opts! { authorize: true })
        };
        assert_eq!(read(early()).unwrap().len(), 1);
        assert_eq!(read(late()).unwrap_err().class(), ErrorClass::Forbidden);

        let ask = |as_of: DateTime<Utc>| {
            let opts = opts! { as_of: as_of, alter_source: true };
            ash::can_outcome((TemporalGated::resource(), "read"), map! { id: 1 }, opts).unwrap()
        };
        let CanOutcome::Yes(Some(subject)) = ask(early()) else { panic!("not allowed") };
        assert_eq!(subject.into_query().unwrap().as_of, Some(AsOf::Instant(early())));
        assert!(matches!(ask(late()), CanOutcome::No(_)));
    }

    #[test]
    fn actors_have_to_be_from_the_same_instant() {
        let can = |actor: Value| {
            ash::can((TemporalGated::resource(), "read"), actor, opts! { as_of: early() })
        };
        let actor = |as_of: DateTime<Utc>| thing().with_metadata(map! { as_of: as_of });
        assert!(can(actor(early()).into()).unwrap());
        assert!(can(map! { id: 1 }.into()).unwrap());
        assert_error::<bool>(can(actor(late()).into()), "Mismatched `as_of`");
    }
}
