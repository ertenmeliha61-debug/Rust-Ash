//! Steps inside of a transaction, and what is undone or rolled back.

use super::*;
use crate::support::{see, seen, stored_values};
use ash::BulkStatus;
use ash::data_layer::mnesia::Mnesia;
use ash::opts::BulkTransaction;
use parking_lot::Mutex;

resource! {
    TransactionPost, domain: ReactorsDomain, data_layer: Mnesia, notifiers: [Recorder];
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :undo_create {
            require_atomic? false
            argument :changeset, :struct
            change |changeset, _context| {
                see(format!("undo {}", changeset.get_data("title")));
                changeset
            }
        }
        create :failing {
            change |changeset, _context| changeset
                .after_action(|_, _| Err::<Record, _>("it broke".into()))
                .after_transaction(|changeset, _| {
                    let mut instead = Record::new(changeset.resource);
                    instead.put("title", "instead");
                    Ok(instead)
                })
        }
        action :charge {
            run |_input, _context| {
                see("charge");
                Ok(())
            }
        }
        action :refund {
            argument :result_to_undo, :term
            run |_input, _context| {
                see("refund");
                Ok(())
            }
        }
        action :undo_all {
            argument :bulk_result, :struct
            run |_input, _context| {
                see("undo all");
                Ok(())
            }
        }
    }
}
/// Starts with an empty table, which belongs to this test until the result is dropped.
fn start() -> impl Sized {
    static TEST: Mutex<()> = Mutex::new(());
    let guard = TEST.lock();
    let store = crate::support::start_mnesia(&[TransactionPost::resource()]);
    crate::support::clear(TransactionPost::resource());
    received();
    (store, guard)
}
fn stored() -> Vec<String> {
    let titles = stored_values(TransactionPost::resource(), "title");
    titles.iter().map(ToString::to_string).collect()
}

reactor! {
    CreateTwo;
    ash { default_domain ReactorsDomain }
    transaction :create_posts, TransactionPost {
        create :post_1, TransactionPost, :create { inputs %{title: value("About Marty McFly")} }
        create :post_2, TransactionPost, :create {
            inputs %{title: value("About Doc Brown")}
            wait_for :post_1
        }
    }
}
reactor! {
    CreateTwoReturnFirst;
    transaction :create_posts, [TransactionPost] {
        create :post_1, TransactionPost, :create { inputs %{title: value("About Marty McFly")} }
        create :post_2, TransactionPost, :create { inputs %{title: value("About Doc Brown")} }
        return :post_1
        timeout 5_000
    }
}
#[test]
fn a_transaction_returns_the_result_of_a_step() {
    let _guard = start();
    assert_eq!(CreateTwo::run((), ()).unwrap().field("title"), "About Doc Brown".into());
    assert_eq!(received().len(), 2);
    let first = CreateTwoReturnFirst::run((), ()).unwrap();
    assert_eq!(first.field("title"), "About Marty McFly".into());
    assert_eq!(stored().len(), 4);
}

reactor! {
    FailInTransaction;
    transaction :create_posts, TransactionPost {
        create :post_1, TransactionPost, :create {
            inputs %{title: value("About Marty McFly")}
            undo :outside_transaction
            undo_action :undo_create
        }
        create :post_2, TransactionPost, :create {
            inputs %{title: value("About Doc Brown")}
            wait_for :post_1
            undo :always
            undo_action :undo_create
        }
        step :fail {
            wait_for :post_2
            run || -> ash::Result<()> {
                assert_eq!(stored().len(), 2);
                panic!("hell")
            }
        }
        return :post_1
    }
    step :never { wait_for :create_posts  run || { see("never"); Ok(()) } }
}
#[test]
fn an_error_rolls_the_transaction_back() {
    let _guard = start();
    assert_error(FailInTransaction::run((), ()), "hell");
    assert!(stored().is_empty());
    assert!(received().is_empty());
    // `:outside_transaction` leaves it to the transaction to revert the step
    assert_eq!(seen(), ["undo About Doc Brown"]);
}

reactor! {
    FailAfterTransaction;
    create :before, TransactionPost, :create {
        inputs %{title: value("Before")}
        undo :outside_transaction
        undo_action :undo_create
    }
    transaction :create_posts, TransactionPost {
        wait_for :before
        create :inside, TransactionPost, :create {
            inputs %{title: value("Inside")}
            undo :always
            undo_action :undo_create
        }
    }
    flunk :fail, "hell" { wait_for :create_posts }
}
#[test]
fn a_committed_transaction_is_not_undone() {
    let _guard = start();
    assert_error(run!(FailAfterTransaction {}), "hell");
    assert_eq!(stored(), ["Inside"]);
    assert_eq!(seen(), ["undo Before"]);
    assert!(received().is_empty());
}

reactor! {
    UseOutside;
    input :suffix
    step :title { run || Ok(map! { text: "About Einstein" }) }
    transaction :create_post, TransactionPost {
        create :post, TransactionPost, :create {
            inputs %{title: input(:suffix), } {
                transform |inputs| map! { title: format!("About{}", inputs["title"]) }
            }
        }
        create :other, TransactionPost, :create {
            inputs %{title: result(:title, [:text])}
            wait_for :post
        }
    }
}
#[test]
fn steps_inside_can_use_what_is_outside() {
    let _guard = start();
    let last = UseOutside::run(map! { suffix: " a dog" }, ()).unwrap();
    assert_eq!(last.field("title"), "About Einstein".into());
    assert_eq!(stored(), ["About Einstein", "About a dog"]);
}

reactor! {
    UndoOutsideTransaction;
    input :posts
    bulk_create :create_posts, TransactionPost {
        initial input(:posts)
        undo :outside_transaction
        undo_action :undo_all
    }
    flunk :fail, "hell" { wait_for :create_posts }
}
reactor! {
    UndoUpdateOutsideTransaction;
    input :posts
    bulk_update :update_posts, TransactionPost {
        initial input(:posts)
        inputs %{title: value("Two")}
        undo :outside_transaction
        undo_action :undo_all
    }
    flunk :fail, "hell" { wait_for :update_posts }
}
reactor! {
    UndoDestroyOutsideTransaction;
    input :posts
    bulk_destroy :destroy_posts, TransactionPost {
        initial input(:posts)
        undo :outside_transaction
        undo_action :undo_all
    }
    flunk :fail, "hell" { wait_for :destroy_posts }
}
#[test]
fn bulk_steps_know_about_surrounding_transactions() {
    let _guard = start();
    let new = || map! { posts: list![map! { title: "One" }] };
    let stored = || {
        let input = map! { title: "One" };
        map! { posts: list![ash::create_input(TransactionPost, input, ()).unwrap()] }
    };
    let runs: [(&str, &dyn Fn() -> Result<Value>); 3] = [
        ("create", &|| UndoOutsideTransaction::run_with(new(), (), &Options::sync())),
        ("update", &|| UndoUpdateOutsideTransaction::run_with(stored(), (), &Options::sync())),
        ("destroy", &|| UndoDestroyOutsideTransaction::run_with(stored(), (), &Options::sync())),
    ];
    for (name, run) in runs {
        assert_error(run(), "hell");
        assert_eq!(seen(), ["undo all"], "{name}");

        let result = ash::transact(&[TransactionPost::resource()], run);
        assert_error(result, "hell");
        assert!(seen().is_empty(), "{name}");
    }
}

reactor! {
    FlunkInTransaction;
    transaction :create_posts, TransactionPost {
        create :post, TransactionPost { inputs title: value("Inside") }
        flunk :fail, "hell" { wait_for :post }
    }
}
#[test]
fn a_surrounding_transaction_is_rolled_back_as_well() {
    let _guard = start();
    let resource = [TransactionPost::resource()];
    let result: Result<()> = ash::transact(&resource, || {
        let outside = Changeset::for_create(TransactionPost, "create", map! { title: "x" }, ());
        ash::create(outside, ())?;
        assert_error(FlunkInTransaction::run((), ()), "hell");
        // Nothing can be committed any more, although the error is ignored
        Ok(())
    });
    assert_error(result, "hell");
    assert!(stored().is_empty());
    assert!(received().is_empty());
}

/// Runs something in a transaction, which ignores what comes out of it.
fn in_transaction<T>(run: impl Fn() -> T) -> Result<()> {
    ash::transact(&[TransactionPost::resource()], || {
        run();
        Ok(())
    })
}
#[test]
fn a_hook_can_not_make_up_for_a_lost_transaction() {
    let _guard = start();
    let create = || {
        let changeset = Changeset::for_create(TransactionPost, "failing", map! { title: "x" }, ());
        ash::create(changeset, ())
    };
    // On its own, the action has a transaction that is over when the hook runs.
    assert_eq!(create().unwrap()["title"], "instead".into());
    assert_error(in_transaction(|| assert_error(create(), "it broke")), "it broke");
    assert!(stored().is_empty());
}
#[test]
fn bulk_actions_report_what_ends_a_surrounding_transaction() {
    let _guard = start();
    for transaction in [BulkTransaction::All, BulkTransaction::Batch] {
        let create = || {
            let opts = opts! { transaction: transaction, return_errors: true };
            ash::bulk_create(vec![map! { title: "x" }], TransactionPost, "failing", opts)
        };
        // A batch has a transaction that is over when the hook runs.
        let recovers = transaction == BulkTransaction::Batch;
        assert_eq!(create().status == BulkStatus::Success, recovers);
        let lost = in_transaction(|| {
            let result = create();
            assert_eq!((result.status, result.error_count), (BulkStatus::Error, 1));
        });
        assert_error(lost, "it broke");
    }
    assert!(stored().is_empty());
}

reactor! {
    PartlyInTransaction;
    create :post, TransactionPost, :create {
        inputs %{title: value("Outside")}
        undo :always
        undo_action :undo_create
    }
    action :charge, TransactionPost, :charge {
        wait_for :post
        undo :always
        undo_action :refund
    }
    transaction :inside, TransactionPost { wait_for :charge  flunk :fail, "hell" }
}
#[test]
fn only_what_the_transaction_does_not_take_back_is_undone() {
    let _guard = start();
    let run = || assert_error(PartlyInTransaction::run((), ()), "hell");
    run();
    assert_eq!(seen(), ["charge", "refund", "undo Outside"]);
    assert_error(in_transaction(run), "hell");
    assert_eq!(seen(), ["charge", "refund"]);
    assert!(stored().is_empty());
}

reactor! {
    PartialSuccess;
    input :posts
    bulk_create :create_posts, TransactionPost, :failing {
        initial input(:posts)
        success_state :partial_success
        transaction :batch
    }
    step :never { wait_for :create_posts  run || { see("never"); Ok(()) } }
}
#[test]
fn a_bulk_step_fails_with_the_transaction_around_it() {
    let _guard = start();
    let run = || {
        let posts = map! { posts: list![map! { title: "One" }] };
        PartialSuccess::run_with(posts, (), &Options::sync())
    };
    run().unwrap();
    assert_eq!(seen(), ["never"]);
    let lost = in_transaction(|| assert_error(run(), "it broke"));
    assert_error(lost, "it broke");
    assert!(seen().is_empty());
}

reactor! {
    NotTransactional;
    transaction :read, ReactorsPost { read :posts, ReactorsPost }
}
#[test]
fn the_data_layer_has_to_support_transactions() {
    assert_error(NotTransactional::run((), ()), "resource does not support transactions");
}
