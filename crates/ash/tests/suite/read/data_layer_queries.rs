//! Queries that stop right before the data layer. Somebody else may run and load them later, so what
//! limits the threads of a load belongs to each load.

use super::*;
use crate::support::id;
use ash::CalculationContext;
use ash::page::Results;
use ash::process;
use ash::resource::calculation::Calculation;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, ThreadId};
use std::time::Duration;

domain! { pub LaterDomain; resources { allow_unregistered? true } }

/// Something that is being loaded, and that waits until the test lets it go on.
struct Started {
    name: Atom,
    thread: ThreadId,
    go_on: Sender<()>,
}
/// Tells the test in the shared context, if there is one, that something started, and waits for it.
fn wait_for_test(name: Atom, context: &Map) {
    let Some(shared) = context.get_atom("shared").and_then(Value::as_map) else { return };
    let Some(Value::Opaque(test)) = shared.get_atom("test") else { return };
    let (go_on, wait) = mpsc::channel();
    let started = Started { name, thread: thread::current().id(), go_on };
    test.downcast_ref::<Sender<Started>>().unwrap().send(started).unwrap();
    if wait.recv_timeout(Duration::from_secs(5)).is_err() {
        panic!("{name} may not go on");
    }
}

struct Waits {
    name: &'static str,
}
impl Calculation for Waits {
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        wait_for_test(self.name.into(), &context.source_context);
        Ok(Some(vec![self.name.into(); records.len()]))
    }
}
struct Panics;
impl Calculation for Panics {
    fn calculate(&self, _: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        panic!("the calculation panicked")
    }
}

// Not private, because private tables are never read by several threads.
resource! {
    pub LaterPost, domain: LaterDomain, data_layer: Ets;
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships {
        has_many :comments, LaterComment, destination_attribute: :post_id
        has_many :other_comments, LaterComment, destination_attribute: :post_id
        has_many :more_comments, LaterComment, destination_attribute: :post_id
        has_many :reviews, LaterReview, destination_attribute: :post_id
        has_many :notes, LaterNote, destination_attribute: :post_id
    }
    calculations {
        calculate :first, :string, {Waits, name: "first"}, async?: true
        calculate :second, :string, {Waits, name: "second"}, async?: true
        calculate :panics, :string, Panics, async?: true
    }
}
resource! {
    pub LaterComment, domain: LaterDomain, data_layer: Ets;
    actions {
        defaults [create: :*]
        read :read {
            primary? true
            prepare before_action(|query, _| {
                let (_, name) = query.accessing_from().expect("comments are only loaded");
                wait_for_test(name, &query.context);
                query
            })
        }
    }
    attributes { uuid_primary_key :id  attribute :post_id, :uuid, public?: true }
}
resource! {
    pub LaterReview, domain: LaterDomain, data_layer: Ets;
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :post_id, :uuid, public?: true }
    relationships { belongs_to :post, LaterPost, define_attribute?: false }
}
resource! {
    /// In a table that only one thread uses at a time.
    pub LaterNote, domain: LaterDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :post_id, :uuid, public?: true }
    relationships {
        has_many :replies, LaterComment, destination_attribute: :post_id
        has_many :other_replies, LaterComment, destination_attribute: :post_id
    }
}

fn create(resource: Resource, input: Map) -> Value {
    id(&ash::create_input(resource, input, ()).unwrap())
}
/// The query for a new post.
fn post() -> Query {
    let post = create(LaterPost::resource(), map! {});
    LaterPost::query().filter(expr!(id == ^post))
}
fn read(query: Query, opts: Opts) -> Results {
    ash::read(query, opts).unwrap()
}
/// The same with a query for the data layer.
fn read_in_steps(query: Query, opts: Opts) -> Results {
    let read = ash::data_layer_query(query, opts).unwrap();
    read.load(read.run(read.query.clone()).unwrap()).unwrap()
}

/// What a query loads waits for this.
struct Test {
    started: Receiver<Started>,
    context: Map,
}
impl Test {
    fn new() -> Self {
        let (sender, started) = mpsc::channel::<Started>();
        Test { started, context: map! { shared: map! { test: Value::opaque(sender) } } }
    }
    fn next(&self) -> Option<Started> {
        self.started.recv_timeout(Duration::from_secs(2)).ok()
    }
    /// Nothing in a group may go on until all of it has started, which can only happen in several
    /// threads.
    #[track_caller]
    fn assert_concurrent(
        &self,
        groups: &[&[&str]],
        load: impl FnOnce() -> Results + Send + 'static,
    ) {
        let loading = process::spawn(&[], load);
        for group in groups {
            let started: Vec<Started> = group.iter().map_while(|_| self.next()).collect();
            let mut names: Vec<Atom> = started.iter().map(|started| started.name).collect();
            names.sort();
            assert_eq!(names, *group, "not everything was started at the same time");
            started.iter().for_each(|started| started.go_on.send(()).unwrap());
        }
        assert_eq!(loading.join().len(), 1);
    }
    /// Everything has to be loaded in the thread that asks for it, one thing after the other.
    #[track_caller]
    fn assert_sequential(&self, names: &[&str], load: impl FnOnce() -> Results + Send + 'static) {
        let loading = process::spawn(&[], move || (load(), thread::current().id()));
        let mut found = vec![];
        for _ in names {
            let started = self.next().expect("something is loaded");
            let other = self.started.recv_timeout(Duration::from_millis(50)).ok();
            let other = other.map(|other| other.name);
            assert_eq!(other, None, "started at the same time as {}", started.name);
            found.push((started.name, started.thread));
            started.go_on.send(()).unwrap();
        }
        let (results, thread) = loading.join();
        assert_eq!(results.len(), 1);
        assert!(found.iter().all(|(_, other)| *other == thread));
        found.sort_by_key(|(name, _)| *name);
        assert_eq!(found.into_iter().map(|(name, _)| name).collect::<Vec<_>>(), names);
    }
}

/// Fails when helper threads are still there after `f`. They share the handles of this thread.
#[track_caller]
fn assert_no_helpers_after<T>(f: impl FnOnce() -> T) -> T {
    let handle = Arc::new(());
    process::put_handle("later", handle.clone());
    let result = f();
    process::delete_handle("later");
    assert_eq!(Arc::strong_count(&handle), 1);
    result
}

#[test]
fn building_leaves_nothing_behind() {
    let everything = ["comments", "other_comments", "first", "second"];
    let query = post().load(everything);
    assert_no_helpers_after(|| ash::data_layer_query(query, ()).unwrap());

    // Also when the thread that built it is gone, while the query still exists.
    let query = post().load(everything);
    let (_read, handle) = thread::spawn(|| {
        let handle = Arc::new(());
        process::put_handle("later", handle.clone());
        (ash::data_layer_query(query, ()).unwrap(), Arc::downgrade(&handle))
    })
    .join()
    .unwrap();
    assert!(handle.upgrade().is_none());
}

#[test]
fn loading_leaves_nothing_behind() {
    let test = Test::new();
    let query = post();
    let load = |names: &[&str], limit: usize| {
        let query = query.clone().load(names);
        let read = ash::data_layer_query(query, opts! { max_concurrency: limit }).unwrap();
        // The same query can be loaded any number of times.
        for _ in 0..2 {
            assert_no_helpers_after(|| {
                let results = read.run(read.query.clone()).unwrap();
                read.load(results).unwrap();
            });
        }
    };
    let panics = |limit: usize| {
        let panic = catch_unwind(AssertUnwindSafe(|| load(&["first", "panics"], limit)));
        assert_eq!(panic.unwrap_err().downcast_ref(), Some(&"the calculation panicked"));
    };
    for limit in [1, 4] {
        load(&["comments", "other_comments", "first", "second"], limit);
        panics(limit);
    }
    // The limits of these loads are gone as well.
    load(&["comments", "other_comments"], 1);
    panics(1);
    let query = query.load(["comments", "other_comments"]).set_context(test.context.clone());
    test.assert_concurrent(&[&["comments", "other_comments"]], || read(query, opts! {}));
}

/// What is loaded at the same time by a read also is by a query for the data layer.
mod load_concurrently {
    use super::*;

    #[track_caller]
    fn check(groups: &[&[&str]]) {
        let test = Test::new();
        let query = post().load(groups.concat().as_slice()).set_context(test.context.clone());
        for load in [read, read_in_steps] {
            let query = query.clone();
            test.assert_concurrent(groups, move || load(query, opts! { max_concurrency: 4 }));
        }
    }

    #[test]
    fn relationships() {
        check(&[&["comments", "other_comments"]]);
    }
    #[test]
    fn calculations() {
        check(&[&["first", "second"]]);
    }
    /// All relationships are loaded before a calculation starts.
    #[test]
    fn relationships_and_calculations() {
        check(&[&["comments", "other_comments"], &["first", "second"]]);
    }

    #[test]
    fn after_the_thread_that_built_the_query_is_gone() {
        let test = Test::new();
        let load: &[&str] = &["comments", "other_comments"];
        let query = post().load(load).set_context(test.context.clone());
        let built = thread::spawn(|| ash::data_layer_query(query, opts! { max_concurrency: 4 }));
        let read = built.join().unwrap().unwrap();
        let results = read.run(read.query.clone()).unwrap();
        test.assert_concurrent(&[load], move || read.load(results).unwrap());
    }

    /// The read that builds the query allows no threads, but the query is loaded after it is done.
    #[test]
    fn after_the_read_that_built_the_query_is_done() {
        let test = Test::new();
        let load: &[&str] = &["comments", "other_comments"];
        let query = post().load(load).set_context(test.context.clone());
        let (sender, built) = mpsc::channel();
        let outer = post().load(["first", "second"]).after_action(move |_, records| {
            let read = ash::data_layer_query(query.clone(), opts! { max_concurrency: 4 })?;
            sender.send(read).unwrap();
            Ok(records)
        });
        super::read(outer, opts! { max_concurrency: 1 });
        let read = built.recv().unwrap();
        let results = read.run(read.query.clone()).unwrap();
        test.assert_concurrent(&[load], move || read.load(results).unwrap());
    }
}

/// The limit is about everything that a read loads.
mod limits {
    use super::*;

    #[track_caller]
    fn assert_sequential(limit: usize, names: &[&str], query: &Query) {
        let test = Test::new();
        for load in [read, read_in_steps] {
            let query = query.clone().set_context(test.context.clone());
            test.assert_sequential(names, move || load(query, opts! { max_concurrency: limit }));
        }
    }
    /// A post with a review, so that a post can be loaded on the review.
    fn reviewed_post() -> Query {
        let post = create(LaterPost::resource(), map! {});
        create(LaterReview::resource(), map! { post_id: &post });
        LaterPost::query().filter(expr!(id == ^post))
    }
    /// Loads something on the post of the review.
    fn on_review(names: &[&str]) -> LoadStatement {
        ("reviews", LoadStatement::from(("post", LoadStatement::from(names)))).into()
    }

    #[test]
    fn apply_to_calculations_and_relationships() {
        for limit in [0, 1] {
            assert_sequential(limit, &["first", "second"], &post().load(["first", "second"]));
            let comments = ["comments", "other_comments"];
            assert_sequential(limit, &comments, &post().load(comments));
        }
    }

    #[test]
    fn apply_to_nested_loads() {
        for limit in [0, 1] {
            let query = reviewed_post().load(on_review(&["first", "second"]));
            assert_sequential(limit, &["first", "second"], &query);
            // With something else to load next to it.
            let names = ["comments", "first", "second"];
            assert_sequential(limit, &names, &query.load("comments"));
        }
    }

    #[test]
    fn count_the_threads_of_nested_loads() {
        let test = Test::new();
        let names = ["comments", "more_comments", "other_comments"];
        let query = reviewed_post().load(on_review(&names)).set_context(test.context.clone());
        for load in [read, read_in_steps] {
            let query = query.clone();
            let loading = process::spawn(&[], move || load(query, opts! { max_concurrency: 2 }));
            let started = [test.next().unwrap(), test.next().unwrap()];
            let third = test.started.recv_timeout(Duration::from_millis(50));
            assert!(third.is_err(), "three threads were used");
            assert_ne!(started[0].thread, started[1].thread);
            started.iter().for_each(|started| started.go_on.send(()).unwrap());
            test.next().unwrap().go_on.send(()).unwrap();
            assert_eq!(loading.join().len(), 1);
        }
    }

    /// Also when it is loaded next to other things, which use several threads.
    #[test]
    fn records_of_a_private_table_are_loaded_on_by_one_thread() {
        let test = Test::new();
        let post = create(LaterPost::resource(), map! {});
        create(LaterNote::resource(), map! { post_id: &post });
        let query = LaterPost::query()
            .filter(expr!(id == ^post))
            .load("comments")
            .load(("notes", ["replies", "other_replies"]))
            .set_context(test.context.clone());
        for load in [read, read_in_steps] {
            let query = query.clone();
            let loading = process::spawn(&[], move || load(query, opts! { max_concurrency: 8 }));
            let started = [test.next().unwrap(), test.next().unwrap()];
            let third = test.started.recv_timeout(Duration::from_millis(50));
            assert!(third.is_err(), "both kinds of replies were loaded at the same time");
            assert!(started.iter().any(|started| started.name == "comments"));
            started.iter().for_each(|started| started.go_on.send(()).unwrap());
            test.next().unwrap().go_on.send(()).unwrap();
            assert_eq!(loading.join().len(), 1);
        }
    }
}
