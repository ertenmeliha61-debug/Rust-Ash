//! Streams of records, in batches.

use crate::support::{assert_error, see, seen};
use ash::opts::StreamStrategy;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::sort::SortOrder;

domain! { pub StreamDomain; resources { allow_unregistered? true } }
resource! {
    pub StreamPost, domain: StreamDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:destroy, create: :*, update: :*]
        read :read {
            primary? true
            pagination keyset?: true, offset?: true, required?: false
        }
        read :offset_only { pagination offset?: true, required?: false }
        read :without_pagination
        read :capped { pagination keyset?: true, required?: false, max_page_size: 2 }
    }
    preparations {
        prepare |query, _| query.after_action(|_, posts: Vec<Record>| {
            see(posts.len().to_string());
            Ok(posts)
        })
    }
    attributes {
        uuid_primary_key :id
        attribute :position, :integer, allow_nil?: false, public?: true
    }
}

fn setup() -> Query {
    for position in 0..10 {
        ash::create_input(StreamPost::resource(), map! { position: position }, ()).unwrap();
    }
    seen();
    StreamPost::query().sort("position")
}
/// The positions of the streamed records, and the sizes of the batches that were read.
fn stream(query: Query, opts: Opts) -> Result<(Vec<i128>, Vec<String>)> {
    let positions = ash::stream(query, opts)?.map(|post| Ok(post?["position"].as_int().unwrap()));
    let positions = positions.collect::<Result<_>>()?;
    Ok((positions, seen()))
}
fn everything() -> Vec<i128> {
    (0..10).collect()
}

#[test]
fn by_keyset() {
    let query = setup();
    let (positions, batches) = stream(query.clone(), opts! { batch_size: 4 }).unwrap();
    assert_eq!((positions, batches), (everything(), ["4", "4", "2"].map(str::to_owned).into()));
    let (positions, batches) = stream(query.clone(), opts! {}).unwrap();
    assert_eq!((positions, batches), (everything(), vec!["10".into()]));
    let (positions, _) = stream(query.clone().limit(7), opts! { batch_size: 5 }).unwrap();
    assert_eq!(positions, everything()[..7]);
    let reversed = StreamPost::query().sort([("position", SortOrder::Desc)]);
    let (positions, _) = stream(reversed, opts! { batch_size: 3 }).unwrap();
    assert!(positions.into_iter().rev().eq(everything()));
    let (positions, batches) = stream(query, opts! { action: "capped", batch_size: 1000 }).unwrap();
    assert_eq!((positions, batches.len()), (everything(), 5));
}

#[test]
fn by_offset() {
    let query = setup();
    for action in ["read", "offset_only", "without_pagination"] {
        for batch_size in [4, 5] {
            let opts = opts! {
                action: action, batch_size: batch_size, stream_with: StreamStrategy::Offset,
            };
            let (positions, batches) = stream(query.clone(), opts).unwrap();
            assert_eq!(positions, everything(), "{action}");
            assert!(batches.len() >= 2);
        }
    }
    let nothing = StreamPost::query().filter(expr!(position < 0));
    let opts = opts! { action: "without_pagination", stream_with: StreamStrategy::Offset };
    assert_eq!(stream(nothing, opts).unwrap().0, []);
}

#[test]
fn by_reading_everything() {
    let query = setup();
    let opts = opts! { batch_size: 3, stream_with: StreamStrategy::FullRead };
    let (positions, batches) = stream(query, opts).unwrap();
    assert_eq!((positions, batches), (everything(), vec!["10".into()]));
}

#[test]
fn of_limited_queries() {
    let query = setup().offset(3).limit(5);
    for strategy in [StreamStrategy::Keyset, StreamStrategy::Offset, StreamStrategy::FullRead] {
        for batch_size in [1, 2, 5, 100] {
            let opts = opts! { batch_size: batch_size, stream_with: strategy };
            let (positions, _) = stream(query.clone(), opts).unwrap();
            assert_eq!(positions, everything()[3..8], "{strategy:?} {batch_size}");
        }
    }
}

#[test]
fn strategies_have_to_be_allowed() {
    let query = setup();
    let opts = || opts! { action: "without_pagination" };
    let error = assert_error(stream(query.clone(), opts()), "does not support streaming");
    assert!(error.has_kind(ErrorKind::NonStreamableAction));
    for strategy in [StreamStrategy::Offset, StreamStrategy::FullRead] {
        let (positions, _) = stream(query.clone(), opts().allow_stream_with(strategy)).unwrap();
        assert_eq!(positions, everything());
    }
    let error = stream(query, opts! { batch_size: 0 });
    assert_error(error, "must be a positive integer");
}

/// A data layer that can neither limit nor skip records.
mod without_limits {
    use super::*;
    use crate::stub_data_layer::StubDataLayer;
    use ash::actions::read::stream::stream_strategy;
    use ash::data_layer::Feature;

    static UNLIMITED: StubDataLayer = StubDataLayer {
        name: "Unlimited",
        lacks: |feature| matches!(feature, Feature::Limit | Feature::Offset),
    };
    resource! {
        pub StreamUnlimited, domain: StreamDomain, data_layer: UNLIMITED;
        actions { defaults [:destroy, update: :*]  read :read { primary? true } }
        attributes { uuid_primary_key :id }
    }

    #[test]
    fn there_are_no_offsets() {
        let query = StreamUnlimited::query().for_read("read", (), ());
        let strategy = |allowed| stream_strategy(&query, None, Some(allowed));
        let error = strategy(StreamStrategy::Offset).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NonStreamableAction);
        assert_eq!(error.get("types"), Some(&list![atom!("keyset"), atom!("offset")]));
        assert_eq!(strategy(StreamStrategy::FullRead).unwrap(), StreamStrategy::FullRead);
        let stream =
            ash::stream(StreamUnlimited, opts! { allow_stream_with: StreamStrategy::Offset });
        assert!(stream.err().unwrap().has_kind(ErrorKind::NonStreamableAction));

        let opts = || {
            let opts = opts! { allow_stream_with: StreamStrategy::Offset }.return_errors(true);
            opts.strategy(&[BulkStrategy::Stream])
        };
        for result in [
            ash::bulk_update(StreamUnlimited, "update", (), opts()),
            ash::bulk_destroy(StreamUnlimited, "destroy", (), opts()),
        ] {
            assert_eq!(result.status, ash::BulkStatus::Error);
            assert!(result.errors.unwrap()[0].has_kind(ErrorKind::NoMatchingBulkStrategy));
        }
    }
}

#[test]
fn records_are_read_when_they_are_needed() {
    let mut posts = ash::stream(setup(), opts! { batch_size: 2 }).unwrap();
    assert_eq!(seen(), Vec::<String>::new());
    posts.next().unwrap().unwrap();
    assert_eq!(seen(), ["2"]);
    posts.nth(1).unwrap().unwrap();
    assert_eq!(seen(), ["2"]);
}

/// Hooks and checks may leave nothing of a batch, or put it in another order. The stream continues
/// after what was read.
mod changed_batches {
    use super::*;
    use ash::policy::{Check, CheckOutcome, PolicyState};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn is_late(post: &Record) -> bool {
        post["position"].as_int() > Some(4)
    }
    /// Passes for the later half of the posts, but only knows that once they were read.
    struct IsLate;
    impl Check for IsLate {
        fn describe(&self) -> String {
            "the post is a late one".into()
        }
        fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
            Ok(CheckOutcome::Unknown)
        }
        fn check(
            &self,
            _: &Value,
            posts: Vec<Record>,
            _: &Map,
            _: &PolicyState,
        ) -> Result<Vec<Record>> {
            Ok(posts.into_iter().filter(is_late).collect())
        }
    }
    resource! {
        pub StreamGuarded, domain: StreamDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions {
            defaults [create: :*, update: :*]
            read :read {
                primary? true
                pagination keyset?: true, offset?: true, required?: false
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :position, :integer, public?: true
            attribute :seen, :boolean, public?: true
        }
        policies {
            policy action_type(:read) { access_type :runtime  authorize_if IsLate }
            policy action_type(:update) { authorize_if always() }
        }
    }
    const STRATEGIES: [StreamStrategy; 2] = [StreamStrategy::Keyset, StreamStrategy::Offset];

    #[test]
    fn by_hooks() {
        let query = setup();
        for strategy in STRATEGIES {
            let opts = || opts! { batch_size: 2, stream_with: strategy };
            let late = query.clone().after_action(|_, posts: Vec<Record>| {
                Ok(posts.into_iter().filter(is_late).collect::<Vec<_>>())
            });
            assert_eq!(stream(late, opts()).unwrap().0, everything()[5..]);
            let reversed = query.clone().after_action(|_, mut posts: Vec<Record>| {
                posts.reverse();
                Ok(posts)
            });
            assert_eq!(stream(reversed, opts()).unwrap().0, [1, 0, 3, 2, 5, 4, 7, 6, 9, 8]);
        }
    }

    #[test]
    fn by_runtime_checks() {
        for position in 0..10 {
            let input = map! { position: position };
            ash::create_input(StreamGuarded, input, opts! { authorize: false }).unwrap();
        }
        let query = || StreamGuarded::query().sort("position");
        for strategy in STRATEGIES {
            let opts = opts! { authorize: true, batch_size: 2, stream_with: strategy };
            assert_eq!(stream(query(), opts).unwrap().0, everything()[5..]);
        }
        let opts = opts! {
            authorize: true, strategy: &[BulkStrategy::Stream], batch_size: 2,
            return_records: true, return_errors: true,
        };
        let updated = ash::bulk_update(query(), "update", map! { seen: true }, opts);
        assert_eq!(updated.records.unwrap().len(), 5);
    }

    /// Records from elsewhere do not say where to go on.
    #[test]
    fn by_records_that_were_not_read() {
        let query = setup();
        for successful in [0, 1] {
            let batches = AtomicUsize::new(0);
            let query = query
                .clone()
                .before_action(move |query| match batches.fetch_add(1, Ordering::SeqCst) {
                    batch if batch < successful => query,
                    _ => query.add_error("the read failed"),
                })
                .after_transaction(|_, result| {
                    let post = |position: i64| {
                        Record::build(StreamPost::resource(), map! { position: position })
                    };
                    result.or_else(|_| Ok((0..3).map(post).collect()))
                });
            let posts: Vec<_> = ash::stream(query, opts! { batch_size: 2 }).unwrap().collect();
            assert_eq!(posts.len(), 2 * successful + 1);
            assert_error(posts.into_iter().last().unwrap(), "Can not continue the stream");
        }
    }
}

#[test]
fn bulk_actions_stream_queries() {
    let query = setup();
    let opts = |allowed: StreamStrategy| {
        opts! {
            strategy: &[BulkStrategy::Stream], allow_stream_with: allowed, return_records: true,
            return_errors: true, batch_size: 3,
        }
    };
    let unpaginated = query.for_read("without_pagination", (), ());
    let input = map! { position: 1 };
    let refused = ash::bulk_update(
        unpaginated.clone(),
        "update",
        input.clone(),
        opts(StreamStrategy::Keyset),
    );
    assert!(refused.errors.unwrap()[0].has_kind(ErrorKind::NoMatchingBulkStrategy));
    let updated = ash::bulk_update(unpaginated, "update", input, opts(StreamStrategy::FullRead));
    assert_eq!(updated.records.unwrap().len(), 10);
}

/// Streamed records are updated as the actor, also when it is not said that there is one to check.
#[test]
fn streamed_records_are_authorized() {
    resource! {
        pub StreamAuthor, domain: StreamDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
    }
    resource! {
        pub StreamAuthored, domain: StreamDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, update: :*]
            create :create { primary? true  change relate_actor(:author, allow_nil?: true) }
        }
        attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
        relationships { belongs_to :author, StreamAuthor }
        policies {
            policy action_type([:read, :create]) { authorize_if always() }
            policy action_type(:update) { authorize_if relates_to_actor_via(:author) }
        }
    }
    let author = || ash::create_input(StreamAuthor::resource(), (), ()).unwrap();
    let actor = author();
    let create = |actor: &Record| {
        let inputs = vec![map! { title: "foo" }, map! { title: "bar" }];
        let opts = opts! { return_records: true, actor: actor };
        ash::bulk_create(inputs, StreamAuthored, "create", opts).records.unwrap()
    };
    let update = |records: Vec<Record>| {
        let opts = opts! {
            strategy: &[BulkStrategy::Stream], return_records: true, return_errors: true,
            actor: &actor,
        };
        ash::bulk_update(records, "update", map! { title: "updated" }, opts)
    };
    let records = update(create(&actor)).records.unwrap();
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| record["title"] == "updated".into()));
    assert_eq!(update(create(&author())).status, ash::BulkStatus::Error);
}
