//! What changesets, queries and action inputs have in common.

use ash::changeset::Phase;
use ash::prelude::*;
use ash::{Subject, SubjectRef};
use std::sync::{Arc, Mutex};

domain! {
    pub TestDomain, name: "SubjectTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

resource! {
    pub Post, name: "SubjectTest.Post", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:destroy, :update]
        default_accept [:title, :body, :published]
        read :read {
            primary? true
            argument :name, :string, public?: false
            argument :age, :integer
        }
        create :create {
            primary? true
            argument :name, :string, public?: false
            argument :age, :integer
        }
        update :retitle { accept [:title]  argument :body, :string }
        action :custom_action, :string {
            argument :name, :string, public?: false
            argument :age, :integer
            run |input, _context| Ok(input.get_argument("name").to_string())
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string
        attribute :body, :string
        attribute :published, :boolean, default: false
    }
}

fn subjects() -> [Subject; 3] {
    [
        Changeset::for_create(Post, "create", (), ()).into(),
        Query::new(Post).for_read("read", (), ()).into(),
        ActionInput::for_action(Post, "custom_action", (), ()).into(),
    ]
}
/// Runs the action of a subject. The result is the one that after action hooks see.
fn run(subject: Subject) -> Result<Value> {
    match subject {
        Subject::Changeset(s) => ash::create(*s, ()).map(Value::from),
        Subject::Query(s) => ash::read(*s, ()).map(|results| results.into_records().into()),
        Subject::ActionInput(s) => ash::run_action(*s, ()),
    }
}

#[test]
fn errors() {
    for subject in subjects() {
        assert!(subject.as_ref().valid());
        let subject = subject.add_error("Error 1").add_error("Error 2");
        assert!(!subject.as_ref().valid());
        assert_eq!(subject.as_ref().errors().len(), 2);
        for text in ["Error 1", "Error 2"] {
            assert!(subject.as_ref().errors().iter().any(|e| e.to_string().contains(text)));
        }
    }
    let fields = kw! { field: "title", message: "is required" };
    for subject in subjects() {
        let subject = subject.add_error(fields.clone());
        assert_eq!(subject.as_ref().errors().len(), 1);
    }
    let errors = [fields, kw! { field: "body", message: "is too short" }].map(AshError::from);
    for subject in subjects() {
        let subject = subject.add_errors([]);
        assert!(subject.as_ref().valid() && subject.as_ref().errors().is_empty());
        let subject = subject.add_errors(errors.clone());
        assert!(!subject.as_ref().valid());
        assert_eq!(subject.as_ref().errors().len(), 2);
    }
}

#[test]
fn context() {
    for subject in subjects() {
        let subject = subject
            .put_context("custom", "value")
            .set_context(map! { level1: map! { a: 1, b: 2 }, shared: map! { key: "shared" } })
            .set_context(map! { level1: map! { b: 3, c: 4 } })
            .set_context(());
        let context = subject.as_ref().context();
        assert_eq!(context.get_atom("custom"), Some(&"value".into()));
        assert_eq!(context.get_atom("level1"), Some(&map! { a: 1, b: 3, c: 4 }.into()));
        assert_eq!(context.get_atom("key"), Some(&"shared".into()));
        let unchanged = subject.clone().set_context(());
        assert_eq!(unchanged.as_ref().context(), context);
    }
}

#[test]
fn arguments() {
    for subject in subjects() {
        let subject = subject
            .set_arguments(map! { ("age"): 42, unknown: 1 })
            .set_private_arguments(map! { name: "value" });
        let borrowed = subject.as_ref();
        assert_eq!(borrowed.get_argument("age"), Value::from(42));
        assert_eq!(borrowed.fetch_argument("name"), Some("value".into()));
        assert_eq!(borrowed.get_argument_or_attribute("name"), Value::from("value"));
        assert_eq!(borrowed.fetch_argument("missing"), None);
        assert_eq!(borrowed.get_argument("missing"), Value::Nil);
        assert_eq!(borrowed.fetch_argument_or_attribute("missing"), None);

        let subject = subject.delete_argument("name");
        assert_eq!(subject.as_ref().fetch_argument("name"), None);
        assert_eq!(subject.as_ref().fetch_argument("age"), Some(42.into()));
        let subject = subject.delete_argument("age");
        assert!(subject.as_ref().arguments().is_empty());
    }
}

#[test]
fn attributes_of_changesets() {
    let post = Record::new(Post::resource()).with("title", "Existing").with("body", "Body");
    let changeset = Changeset::new(&post).change_attribute("title", "Updated");
    let subject = SubjectRef::from(&changeset);
    assert_eq!(subject.get_attribute("title"), Value::from("Updated"));
    assert_eq!(subject.get_attribute("body"), Value::from("Body"));
    assert_eq!(subject.get_attribute("missing"), Value::Nil);
    assert_eq!(subject.get_argument_or_attribute("body"), Value::from("Body"));
    let changeset = Changeset::for_update(&post, "retitle", map! { body: "New" }, ());
    let subject = SubjectRef::from(&changeset);
    assert_eq!(subject.get_argument_or_attribute("body"), Value::from("New"));
    assert_eq!(subject.get_attribute("body"), Value::from("Body"));
}

#[test]
fn hooks_run_for_every_kind_of_subject() {
    for subject in subjects() {
        let kind = subject.as_ref().kind();
        let log = Arc::new(Mutex::new(vec![]));
        let note = |name: &'static str| {
            let log = log.clone();
            move || log.lock().unwrap().push(name)
        };
        let [before, before_first] = ["before", "before first"].map(note);
        let [transaction, transaction_first] = ["transaction", "transaction first"].map(note);
        let [around, around_first] = ["around", "around first"].map(note);
        let [after, after_transaction] = ["after", "after transaction"].map(note);
        let [after_first, after_transaction_first] =
            ["after first", "after transaction first"].map(note);
        let [transaction_last, after_transaction_last, around_last] =
            ["transaction last", "after transaction last", "around last"].map(note);
        let subject = subject
            .before_action(move |subject| {
                before();
                subject
            })
            .before_action_first(move |subject| {
                before_first();
                subject
            })
            .after_action(move |subject, value| {
                assert_eq!(subject.kind(), kind);
                after();
                Ok(value)
            })
            .after_action_first(move |_subject, value| {
                after_first();
                Ok(value)
            })
            .before_transaction(move |subject| {
                transaction();
                Ok(subject)
            })
            .before_transaction(move |subject| {
                transaction_last();
                Ok(subject)
            })
            .before_transaction_first(move |subject| {
                transaction_first();
                Ok(subject)
            })
            .after_transaction(move |_subject, result| {
                after_transaction();
                result
            })
            .after_transaction(move |_subject, result| {
                after_transaction_last();
                result
            })
            .after_transaction_first(move |_subject, result| {
                after_transaction_first();
                result
            })
            .around_transaction(move |subject, run| {
                around();
                run(subject)
            })
            .around_transaction(move |subject, run| {
                around_last();
                run(subject)
            })
            .around_transaction_first(move |subject, run| {
                around_first();
                run(subject)
            });
        run(subject).unwrap();
        let expected = [
            "around first",
            "around",
            "around last",
            "transaction first",
            "transaction",
            "transaction last",
            "before first",
            "before",
            "after first",
            "after",
            "after transaction first",
            "after transaction",
            "after transaction last",
        ];
        assert_eq!(*log.lock().unwrap(), expected, "{kind:?}");
    }
}

#[test]
fn results_are_values() {
    let [changeset, query, input] = subjects();
    let is_record = |value: &Value| value.as_record().is_some();
    let changeset =
        changeset.after_action(move |_, value| Ok(value)).around_transaction(move |s, run| {
            let result = run(s)?;
            assert!(is_record(&result));
            Ok(result)
        });
    let created = run(changeset).unwrap();
    let query = query.after_action(|_, value| {
        assert!(value.as_list().is_some());
        Ok(Value::from(Vec::<Value>::new()))
    });
    assert_eq!(run(query).unwrap(), Value::from(Vec::<Value>::new()));
    assert!(is_record(&created));
    let input = input.set_private_argument("name", "x").after_action(|_, value| Ok(value));
    assert_eq!(run(input).unwrap(), Value::from("x"));
}

#[test]
fn pages_survive_hooks() {
    let query = Subject::from(Query::new(Post).for_read("read", (), ()))
        .around_transaction(|subject, run| run(subject))
        .into_query()
        .unwrap();
    assert!(ash::read(query, ()).unwrap().page().is_none());
}

#[test]
fn wrong_results_are_errors() {
    let subject = Subject::from(Changeset::for_create(Post, "create", (), ()))
        .after_action(|_, _| Ok(Value::from(1)));
    let error = run(subject).unwrap_err();
    assert!(error.to_string().contains("Expected a record"), "{error}");
}

#[test]
fn conversions() {
    let [changeset, query, input] = subjects();
    assert_eq!(changeset.as_ref().as_changeset().map(|c| c.phase), Some(Phase::Pending));
    assert!(changeset.as_ref().as_query().is_none());
    assert!(query.into_action_input().is_none());
    assert_eq!(input.as_ref().action().map(|a| a.name.to_string()).unwrap(), "custom_action");
}
