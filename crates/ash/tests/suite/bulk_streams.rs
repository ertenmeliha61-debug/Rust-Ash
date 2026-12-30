//! Results of bulk actions that are read while the action runs.

use crate::bulk_create::{Author, Note, Post, Secret};
use crate::bulk_support::{ATOMIC, ATOMIC_BATCHES, STRATEGIES, STREAM, Subject, count, title};
use crate::support::{assert_error, id, see, seen, stored, stored_values};
use crate::{bulk_destroy, bulk_update};
use ash::bulk::{BatchItem, BulkStream};
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::{BulkStatus, BulkTarget};

fn titles<const N: usize>(titles: [&str; N]) -> Vec<Map> {
    titles.into_iter().map(|title| map! { title: title }).collect()
}
fn records() -> Opts {
    Opts::new().return_records(true).batch_size(2)
}
fn create(inputs: Vec<Map>, action: &str, opts: Opts) -> BulkStream<'static> {
    ash::bulk_create_stream(inputs, Post, action, opts).unwrap()
}
/// What a stream contains: the titles of records, `error` and `notification`.
fn describe(stream: impl IntoIterator<Item = BatchItem<Record>>) -> Vec<String> {
    let describe = |item| match item {
        BatchItem::Ok(record) => title(&record),
        BatchItem::Error(error) => format!("error {:?}", AshError::class(&error)),
        BatchItem::Notification(notification) => {
            format!("notification {}", title(&notification.data.unwrap()))
        }
    };
    stream.into_iter().map(describe).collect()
}

#[test]
fn actions_run_while_the_results_are_read() {
    let inputs = || {
        ["a", "b", "c", "d", "e"].into_iter().map(|title| {
            see(format!("input {title}"));
            map! { title: title }
        })
    };
    let mut stream = ash::bulk_create_stream(inputs(), Post, "create", records()).unwrap();
    assert!(seen().is_empty());
    let Some(BatchItem::Ok(first)) = stream.next() else { panic!("a record") };
    assert_eq!((title(&first).as_str(), stored(Post::resource()).len()), ("a", 2));
    assert_eq!(seen(), ["input a", "input b"]);
    drop(stream);
    assert_eq!(stored(Post::resource()).len(), 2);

    assert!(describe(create(vec![], "create", records())).is_empty());
    let stream = create(titles(["x", "y", "z"]), "create", Opts::new().return_nothing(true));
    assert!(describe(stream).is_empty());
    assert_eq!(stored(Post::resource()).len(), 5);
}

resource! {
    pub Public, domain: crate::bulk_create::Blog, data_layer: Ets;
    actions { defaults [:read, create: [:title]] }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
}
#[test]
fn batches_can_run_at_the_same_time() {
    let inputs = (0..20).map(|i| map! { title: format!("{i}") });
    let opts = records().max_concurrency(3);
    let mut stream = ash::bulk_create_stream(inputs, Public, "create", opts).unwrap();
    stream.next();
    assert_eq!(stored(Public::resource()).len(), 6);
    let expected: Vec<String> = (1..20).map(|i| i.to_string()).collect();
    assert_eq!(describe(stream), expected);
}

#[test]
fn streams_contain_what_was_asked_for() {
    let run = |action: &str, titles: Vec<Map>, opts: Opts| {
        let items = describe(create(titles, action, opts.batch_size(2)));
        (items, count(&seen(), "notified"))
    };
    let abc = || titles(["a", "b", "c"]);
    let notifications = || Opts::new().return_notifications(true);
    let both = ["a", "b", "notification b", "notification a", "c", "notification c"];
    assert_eq!(
        run("create", abc(), notifications()),
        (both.iter().filter(|s| s.len() > 1).map(|s| s.to_string()).collect(), 0)
    );
    assert_eq!(
        run("create", abc(), notifications().return_records(true)),
        (both.map(String::from).to_vec(), 0)
    );
    let notify = records().notify(true);
    assert_eq!(run("create", abc(), notify), (["a", "b", "c"].map(String::from).to_vec(), 3));

    // Errors are part of the stream, and do not end it.
    let mixed = || titles(["a", "fail", "b"]);
    for action in ["fail_transaction", "fail_action", "panic"] {
        let (items, _) = run(action, mixed(), records().stop_on_error(true));
        let class = if action == "fail_action" { "Invalid" } else { "Unknown" };
        assert_eq!(items, ["a".into(), format!("error {class}"), "b".into()], "{action}");
    }
}

#[test]
fn notifications_are_sent_after_each_batch() {
    let mut stream = create(titles(["a", "b", "c"]), "create", records().notify(true));
    stream.next();
    assert_eq!(seen(), ["notified b", "notified a"]);
    assert_eq!(describe(stream), ["b", "c"]);
    assert_eq!(seen(), ["notified c"]);
}

#[test]
fn hooks_and_loads_work() {
    let author = ash::create_input(Author, map! { name: "fred" }, ()).unwrap();
    let input = |title: &str| map! { title: title, author_id: &author["id"] };
    let inputs = ["a", "b", "c", "", "e"].map(input).to_vec();
    let stream = create(inputs, "recover", records().load("author"));
    let created: Vec<Record> = stream.records().collect::<ash::Result<_>>().unwrap();
    assert_eq!(created.len(), 5);
    assert!(created.iter().any(|record| title(record) == "recovered"));
    for record in created {
        assert_eq!(record.related("author").expect("loaded")["name"], Value::from("fred"));
    }
    assert_eq!(count(&seen(), "transaction"), 4);

    let stream = ash::bulk_create_stream(
        titles(["a", "b", "c", "fail", "e"]),
        Note,
        "with_hooks",
        records(),
    );
    assert_eq!(describe(stream.unwrap()).len(), 5);
    assert_eq!(count(&seen(), "transaction"), 4);
}

#[test]
fn hooks_run_for_refused_records() {
    let stream = create(titles(["a", "b", "c", "fail", "e"]), "refuse_fail", records());
    assert_eq!(describe(stream), ["a", "b", "c", "error Invalid", "e"]);
    let seen = seen();
    assert_eq!((count(&seen, "transaction"), count(&seen, "transaction error")), (5, 1));
    assert_eq!(stored(Post::resource()).len(), 4);
}

#[test]
fn everything_is_authorized() {
    let inputs = |allowed: [bool; 3]| {
        allowed.map(|allowed| map! { title: "a", ("authorize?"): allowed }).to_vec()
    };
    let run = |allowed| {
        let opts = records().authorize(true);
        describe(ash::bulk_create_stream(inputs(allowed), Secret, "allowed", opts).unwrap())
    };
    assert_eq!(run([true; 3]), ["a"; 3]);
    seen();
    assert_eq!(run([false; 3]), ["error Forbidden"; 3]);
    assert_eq!(seen(), ["transaction error Forbidden"; 3]);
    assert_eq!(run([true, false, true]), ["a", "error Forbidden", "a"]);
}

#[test]
fn some_options_need_all_results() {
    let refused = |opts: Opts, option: &str| {
        let created = ash::bulk_create_stream(titles(["a"]), Post, "create", opts.clone());
        assert_error(created.map(|_| ()), option);
        let updated = ash::bulk_update_stream(Post, "update", map! {}, opts.clone());
        assert_error(updated.map(|_| ()), option);
        let destroyed = ash::bulk_destroy_stream(Post, "destroy", map! {}, opts);
        assert_error(destroyed.map(|_| ()), option);
    };
    refused(records().transaction(BulkTransaction::All), "Cannot specify `transaction: :all`");
    refused(records().sorted(true), "Cannot specify `sorted?: true`");
    // So is what would fail anyway.
    assert!(ash::bulk_create_stream(titles(["a"]), Post, "nothing", records()).is_err());
    let opts = records().strategy(ATOMIC);
    let not_atomic = ash::bulk_update_stream(bulk_update::Post, "with_change", map! {}, opts);
    assert_error(not_atomic.map(|_| ()), "had no matching bulk strategy that could be used");
}

#[test]
fn streams_can_be_connected() {
    let stored = || stored_values(bulk_update::Post::resource(), "title2");
    let created = || {
        let inputs = titles(["a", "b", "c"]);
        let stream = ash::bulk_create_stream(inputs, bulk_update::Post, "create", records());
        BulkTarget::Stream(Box::new(stream.unwrap().records().filter_map(Result::ok)))
    };
    for strategy in [ATOMIC_BATCHES, STREAM] {
        let opts = || records().resource(bulk_update::Post::resource()).strategy(strategy);
        let input = map! { title2: "new" };
        let mut updated =
            ash::bulk_update_stream(created(), "update", input.clone(), opts()).unwrap();
        assert!(matches!(updated.next(), Some(BatchItem::Ok(_))));
        assert_eq!(stored(), ["new", "new"].map(Value::from));

        let rest = updated.records().filter_map(Result::ok);
        let rest = BulkTarget::Stream(Box::new(rest));
        let destroyed = ash::bulk_destroy_stream(rest, "destroy", map! {}, opts()).unwrap();
        // The records of an atomic batch have no order.
        assert_eq!(describe(destroyed).len(), 2, "{strategy:?}");
        assert_eq!(stored().len(), 1);
        let result = ash::bulk_update(created(), "update", input, opts());
        assert_eq!((result.status, result.records.unwrap().len()), (BulkStatus::Success, 3));
        crate::support::clear(bulk_update::Post::resource());
    }
}

type Run = fn(BulkTarget, &str, Opts) -> ash::Result<BulkStream<'static>>;
/// Updates and destroys posts with each strategy.
fn check_existing(subject: &Subject, run: Run) {
    let on = |titles: &[&str], action: &str, opts: Opts| {
        let created = subject.seed(titles);
        let query = Query::new((subject.resource)()).sort("title");
        let items: Vec<_> = run(query.into(), action, opts).unwrap().collect();
        let written = (subject.written)(created.len(), stored((subject.resource)()));
        (items, seen(), written)
    };
    for strategy in STRATEGIES {
        let opts = || records().strategy(strategy);
        let (items, seen, _) =
            on(&["a", "b", "fail", "z"], "fail_transaction", opts().load("author"));
        for item in &items {
            if let BatchItem::Ok(record) = item {
                assert_eq!(record.related("author").expect("loaded")["name"], Value::from("fred"));
            }
        }
        // Each batch lists its records first.
        let expected = if strategy == STREAM && subject.one_by_one {
            ["a", "b", "error Unknown", "z"]
        } else {
            ["a", "b", "z", "error Unknown"]
        };
        assert_eq!(describe(items), expected, "{strategy:?}");
        assert_eq!(count(&seen, "transaction"), 4);

        // Without records there are only errors.
        let (items, seen, written) = on(&["a", "b", "c"], "impossible", opts().return_errors(true));
        let errors = match strategy {
            STREAM => 3,
            ATOMIC_BATCHES if !subject.one_by_one => 2,
            _ => 1,
        };
        assert_eq!(describe(items), vec!["error Invalid"; errors], "{strategy:?}");
        assert_eq!((count(&seen, "transaction error"), written), (errors, 0));

        let opts = || opts().return_notifications(true);
        assert_eq!(describe(on(&["a"], "note", opts()).0), ["a", "notification a"]);
        assert!(on(&[], "note", opts()).0.is_empty());
        assert_eq!(run(BulkTarget::Records(vec![]), "note", opts()).unwrap().count(), 0);
    }
}
/// The hooks of manual actions run as well.
fn check_manual(subject: &Subject, run: Run) {
    subject.seed(&["a", "b", "fail"]);
    let query = Query::new((subject.resource)()).sort("title");
    let items = describe(run(query.into(), "with_hooks", records().strategy(STREAM)).unwrap());
    assert_eq!(items, ["a", "b", "recovered"]);
    let seen = seen();
    assert_eq!((count(&seen, "transaction"), count(&seen, "recovered")), (2, 1));
}
#[test]
fn updates() {
    let run: Run = |target, action, opts| {
        ash::bulk_update_stream(target, action, map! { title2: "new" }, opts)
    };
    check_existing(&bulk_update::POSTS, run);
    check_manual(&bulk_update::POSTS, run);
}
#[test]
fn destroys() {
    let run: Run = |target, action, opts| ash::bulk_destroy_stream(target, action, map! {}, opts);
    check_existing(&bulk_destroy::POSTS, run);
    check_manual(&bulk_destroy::NOTES, run);
}

#[test]
fn a_failing_read_is_part_of_the_stream() {
    use bulk_update::Gated;
    ash::create_input(Gated, map! {}, Opts::new().authorize(false)).unwrap();
    let opts = || records().strategy(STREAM);
    let updated = ash::bulk_update_stream(Gated, "cancel", map! {}, opts()).unwrap();
    assert_eq!(describe(updated), ["error Forbidden"]);
    let destroyed = ash::bulk_destroy_stream(Gated, "delete", map! {}, opts()).unwrap();
    assert_eq!(describe(destroyed), ["error Forbidden"]);
    assert_eq!(stored_values(Gated::resource(), "state"), [Value::atom("pending")]);
}

#[test]
fn notifications_of_a_batch_that_was_rolled_back_are_not_sent() {
    use bulk_update::{Note, Order};
    let order = |title: &str| ash::create_input(Order, map! { title: title }, ()).unwrap();
    let orders = vec![order("ok"), order("fail")];
    let expected = id(&orders[0]);
    seen();
    let input = map! { notes: [map! { title: "note" }] };
    let opts = records().batch_size(1).notify(true).strategy(STREAM);
    let updated = ash::bulk_update_stream(orders, "add_notes", input, opts).unwrap();
    assert_eq!(describe(updated), ["ok", "error Unknown"]);
    assert_eq!(count(&seen(), "notified note"), 1);
    assert_eq!(stored_values(Note::resource(), "order_id"), [expected]);
}

resource! {
    pub Ranked, domain: crate::bulk_create::Blog, data_layer: Ets;
    actions { defaults [:read, :destroy, create: [:rank]] }
    attributes { uuid_primary_key :id  attribute :rank, :integer }
}
/// The keyset of a private value refers to its record, which is destroyed before the next batch is
/// read.
#[test]
fn destroyed_records_do_not_end_the_stream() {
    let create = |ranks: &[i64]| {
        let inputs: Vec<Map> = ranks.iter().map(|rank| map! { rank: *rank }).collect();
        let result = ash::bulk_create(inputs, Ranked, "create", ());
        assert_eq!(result.status, BulkStatus::Success);
    };
    create(&[3, 5, 1, 2, 4]);
    let opts = records().batch_size(1).strategy(STREAM);
    let result = ash::bulk_destroy(Query::new(Ranked).sort("rank"), "destroy", map! {}, opts);
    assert_eq!((result.status, result.error_count), (BulkStatus::Success, 0));
    assert!(stored(Ranked::resource()).is_empty());
    let ranks: Vec<Value> = result.records.unwrap().iter().map(|r| r["rank"].clone()).collect();
    assert_eq!(ranks, [1, 2, 3, 4, 5].map(Value::from));

    create(&[1, 2]);
    let mut stream =
        ash::stream(Query::new(Ranked).sort("rank"), Opts::new().batch_size(1)).unwrap();
    assert!(stream.next().unwrap().unwrap().get_metadata("stream_position").is_none());
}
