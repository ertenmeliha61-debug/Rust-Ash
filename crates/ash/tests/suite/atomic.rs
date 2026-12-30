//! Expressions as values of attributes in creates (`atomic_set`), and where they can be used.

use crate::support::{assert_error, stored};
use ash::changeset::Changeset;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::change::{AtomicChange, Change};
use ash::types::Atomic;
use ash::{BulkResult, BulkStatus};

/// Sets the counter with `atomic_set`, and the title with an atomic when there is one.
struct SetValues {
    counter: i64,
    title: Option<&'static str>,
}
impl Change for SetValues {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let changeset = changeset.force_change_attribute("counter", self.counter);
        match self.title {
            Some(title) => changeset.force_change_attribute("title", title),
            None => changeset,
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        let mut change = AtomicChange::set_on_create("counter", expr!(^self.counter));
        if let Some(title) = self.title {
            change.atomics.push((atom!("title"), expr!(^title).into()));
        }
        Ok(Atomic::Atomic(change))
    }
}
struct ErrorInAtomic;
impl Change for ErrorInAtomic {
    fn has_change(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Err(AshError::invalid_attribute("counter", "nope"))
    }
}
struct UncastableAtomic;
impl Change for UncastableAtomic {
    fn has_change(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::set("counter", "not a number")))
    }
}

domain! {
    pub TestDomain, name: "AtomicTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

resource! {
    pub RequiredFieldPost, name: "AtomicTest.RequiredFieldPost", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy]
        create :create { accept [:title, :required_field] }
        create :create_with_nilable_atomic {
            accept [:title]
            argument :value, :string, public?: true
            change atomic_set(:required_field, expr(^arg(:value)))
        }
        create :create_with_safe_atomic {
            accept [:title]
            change atomic_set(:required_field, expr("safe_value"))
        }
        create :create_with_conditional_nil {
            accept [:title]
            argument :condition, :boolean, public?: true
            change atomic_set(
                :required_field,
                expr(if ^arg(:condition) { "value" } else { nil })
            )
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :required_field, :string, public?: true, allow_nil?: false
    }
}
resource! {
    pub Comment, name: "AtomicTest.Comment", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :body, :string, public?: true
    }
    relationships { belongs_to :post, Post, public?: true }
}
resource! {
    pub Post, name: "AtomicTest.Post", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create { accept [:title, :counter] }
        create :create_with_atomic_set { accept [:title]  change atomic_set(:counter, expr(10)) }
        create :create_with_now { accept [:title]  change atomic_set(:created_at, expr(now())) }
        create :create_with_custom_change {
            accept [:title]
            change (SetValues { counter: 77, title: None })
        }
        create :create_with_mixed_atomics {
            accept [:title]
            change (SetValues { counter: 99, title: Some("Modified Title") })
        }
        create :create_with_error { accept []  change ErrorInAtomic }
        update :update_with_mixed_atomics {
            accept [:title]
            change (SetValues { counter: 99, title: Some("Modified Title") })
        }
        update :bump { change ErrorInAtomic  change atomic_update(:counter, expr(counter + 1)) }
        update :set_uncastable { change UncastableAtomic }
        update :double {
            require_atomic? false
            change atomic_update(:counter, expr(counter + 1))
            change atomic_update(:counter, expr(^atomic_ref(:counter) * 2))
        }
        destroy :destroy_with_error { change ErrorInAtomic }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :counter, :integer, public?: true, default: 0
        attribute :created_at, :utc_datetime_usec, public?: true
    }
    aggregates { count :comment_count, :comments }
    relationships { has_many :comments, Comment }
}

fn new(action: &str) -> Changeset {
    Changeset::for_create(Post, action, map! { title: "Test" }, ())
}
fn create(changeset: Changeset) -> Record {
    ash::create(changeset, ()).unwrap()
}
fn returning() -> Opts {
    opts! { return_records: true, return_errors: true }
}

mod atomic_set {
    use super::*;

    #[test]
    fn in_actions() {
        let post = create(new("create_with_atomic_set"));
        assert_eq!(post.value("title"), Value::from("Test"));
        assert_eq!(post.value("counter"), Value::from(10));

        let before = ash::UtcDateTime::now();
        let post = create(new("create_with_now"));
        let created_at = post.value("created_at");
        assert!(Value::from(before) <= created_at, "{created_at:?}");
        assert!(created_at <= Value::from(ash::UtcDateTime::now()), "{created_at:?}");
    }

    #[test]
    fn on_a_changeset() {
        let post = create(new("create").atomic_set("counter", expr!(42)));
        assert_eq!(post.value("counter"), Value::from(42));
    }

    #[test]
    fn by_custom_changes() {
        let post = create(new("create_with_custom_change"));
        assert_eq!(post.value("counter"), Value::from(77));
        let post = create(new("create_with_mixed_atomics"));
        assert_eq!(post.value("counter"), Value::from(99));
        assert_eq!(post.value("title"), Value::from("Modified Title"));

        let post = create(new("create"));
        let changeset = Changeset::for_update(&post, "update_with_mixed_atomics", (), ());
        let updated = ash::update(changeset, ()).unwrap();
        assert_eq!(updated.value("counter"), Value::from(99));
        assert_eq!(updated.value("title"), Value::from("Modified Title"));
    }

    #[test]
    fn atomic_refs_are_values_of_the_changeset() {
        let changeset = new("create_with_atomic_set").clear_change("counter");
        let changeset = Changeset { create_atomics: vec![], ..changeset };
        let changeset = changeset.atomic_set("counter", expr!((^atomic_ref("counter") || 0) + 5));
        assert_eq!(create(changeset).value("counter"), Value::from(5));

        let changeset = Changeset::for_create(Post, "create", map! { counter: 10 }, ())
            .atomic_set("counter", expr!(^atomic_ref("counter") + 5));
        assert_eq!(create(changeset).value("counter"), Value::from(15));
    }

    #[test]
    fn related_data_does_not_exist_yet() {
        let errors = |value: Expr| {
            let changeset = new("create").atomic_set("counter", value);
            assert!(!changeset.valid);
            let [error] = &changeset.errors[..] else { panic!("{:?}", changeset.errors) };
            error.to_string()
        };
        let message = errors(expr!(comments.body));
        assert!(message.contains("atomic_set cannot reference related fields"), "{message}");
        let message = errors(expr!(if exists(comments, body == "test") { 1 } else { 0 }));
        assert!(message.contains("atomic_set cannot use exists with relationships"), "{message}");
        let message = errors(expr!(comment_count));
        assert!(message.contains("atomic_set cannot reference related aggregates"), "{message}");
    }

    #[test]
    fn atomic_updates_are_not_possible() {
        let changeset = new("create").atomic_update("counter", expr!(counter + 1));
        assert_error(ash::create(changeset, ()), "atomic_update cannot be used on create actions");
    }

    #[test]
    fn in_bulk() {
        for (action, counter) in [("create_with_atomic_set", 10), ("create_with_custom_change", 77)]
        {
            let inputs = ["1", "2", "3"].map(|title| map! { title: title });
            let result = ash::bulk_create(inputs, Post, action, returning());
            assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
            let records = result.records.unwrap();
            assert_eq!(records.len(), 3);
            assert!(records.iter().all(|record| record.value("counter") == Value::from(counter)));
        }
    }
}

/// Expressions must not set `nil` where that is not allowed.
mod required_attributes {
    use super::*;

    fn run(action: &str, params: Map) -> Result<Record> {
        ash::create(Changeset::for_create(RequiredFieldPost, action, params, ()), ())
    }
    fn run_bulk(action: &str, inputs: Vec<Map>) -> BulkResult {
        ash::bulk_create(inputs, RequiredFieldPost, action, returning().stop_on_error(true))
    }

    #[test]
    fn values_known_early() {
        assert_error(
            run("create_with_nilable_atomic", map! { title: "Test", value: Value::Nil }),
            "required",
        );
        let post = run("create_with_safe_atomic", map! { title: "Test" }).unwrap();
        assert_eq!(post.value("required_field"), Value::from("safe_value"));
        let post = run("create_with_nilable_atomic", map! { value: "provided" }).unwrap();
        assert_eq!(post.value("required_field"), Value::from("provided"));
    }

    #[test]
    fn conditional_values() {
        let action = "create_with_conditional_nil";
        assert_error(run(action, map! { condition: false }), "required");
        let post = run(action, map! { condition: true }).unwrap();
        assert_eq!(post.value("required_field"), Value::from("value"));
    }

    #[test]
    fn in_bulk() {
        let action = "create_with_nilable_atomic";
        let result = run_bulk(action, vec![map! { value: Value::Nil }, map! { value: "valid" }]);
        assert_eq!(result.status, BulkStatus::Error, "{result:?}");
        assert!(!result.errors.unwrap().is_empty());
        let result = run_bulk(action, vec![map! { value: "a" }, map! { value: "b" }]);
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        assert_eq!(result.records.unwrap()[1].value("required_field"), Value::from("b"));

        let action = "create_with_conditional_nil";
        let result = run_bulk(action, vec![map! { condition: false }]);
        assert_eq!(result.status, BulkStatus::Error);
        let result = run_bulk(action, vec![map! { condition: true }, map! { condition: true }]);
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        assert_eq!(result.records.unwrap().len(), 2);
    }
}

/// Errors that are returned by the atomic implementation of a change.
mod errors_of_changes {
    use super::*;

    fn with(strategy: BulkStrategy) -> Opts {
        returning().strategy(&[strategy])
    }
    #[track_caller]
    fn assert_invalid_counter(errors: &[AshError], text: &str) {
        let is_expected = |error: &AshError| {
            error.kind() == ErrorKind::InvalidAttribute
                && error.get_field() == Some(atom!("counter"))
                && error.to_string().contains(text)
        };
        let expected =
            errors.iter().any(|error| is_expected(error) || error.errors().iter().any(is_expected));
        assert!(expected, "{errors:?}");
        let counters: Vec<Value> =
            stored(Post::resource()).iter().map(|record| record.value("counter")).collect();
        assert!(counters.iter().all(|counter| *counter == Value::from(0)));
    }

    #[test]
    fn make_a_fully_atomic_changeset_invalid() {
        let resource = Post::resource();
        let action = resource.action("bump").unwrap();
        match Changeset::fully_atomic(resource, action, (), ()).unwrap() {
            Atomic::Atomic(changeset) => {
                assert!(!changeset.valid);
                assert_invalid_counter(&changeset.errors, "nope");
            }
            Atomic::NotAtomic(reason) => panic!("{reason}"),
        }
    }

    #[test]
    fn fail_updates() {
        let post = create(new("create"));
        for (action, text) in [("bump", "nope"), ("set_uncastable", "")] {
            for strategy in [BulkStrategy::Atomic, BulkStrategy::Stream] {
                let result = ash::bulk_update(Query::new(Post), action, (), with(strategy));
                assert_eq!(result.status, BulkStatus::Error);
                assert_invalid_counter(&result.errors.unwrap(), text);
            }
            let error = ash::update(Changeset::for_update(&post, action, (), ()), ()).unwrap_err();
            assert_invalid_counter(&[error], text);
        }
    }

    #[test]
    fn fail_destroys_and_creates() {
        create(new("create"));
        let opts = with(BulkStrategy::Atomic);
        let result = ash::bulk_destroy(Query::new(Post), "destroy_with_error", (), opts);
        assert_eq!(result.status, BulkStatus::Error);
        assert_invalid_counter(&result.errors.unwrap(), "nope");
        assert_eq!(stored(Post::resource()).len(), 1);

        let result = ash::bulk_create([map! {}], Post, "create_with_error", returning());
        assert_eq!(result.status, BulkStatus::Error);
        assert_invalid_counter(&result.errors.unwrap(), "nope");
        assert_eq!(stored(Post::resource()).len(), 1);
    }
}

#[test]
fn atomic_refs_see_previous_changes() {
    let post = create(new("create"));
    for (opts, expected) in [(opts! {}, 2), (opts! { atomic_upgrade: false }, 6)] {
        let changeset = Changeset::for_update(&post, "double", (), ());
        let updated = ash::update(changeset, opts).unwrap();
        assert_eq!(updated.value("counter"), Value::from(expected));
    }
}

/// Conditions and checks that are evaluated by the data layer.
mod in_the_data_layer {
    use super::*;
    use ash::policy::PolicyAuthorizer;
    use ash::resource::change::AtomicValidation;
    use ash::resource::validation::Validation;

    /// Does nothing, but forces conditions to be evaluated atomically.
    struct AtomicOnly;
    impl Validation for AtomicOnly {
        fn validate(&self, _: ash::SubjectRef<'_>, _: &Context) -> Result<()> {
            unreachable!()
        }
        fn has_validate(&self) -> bool {
            false
        }
        fn is_atomic(&self) -> bool {
            true
        }
        fn atomic(
            &self,
            _: ash::SubjectRef<'_>,
            _: &Context,
        ) -> Result<Atomic<Vec<AtomicValidation>>> {
            Ok(Atomic::Atomic(vec![]))
        }
    }
    resource! {
        pub Author, name: "AtomicTest.Author", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, create: :*, update: :*]
            update :with_conditional_validation {
                accept [:bio, :name, :score]
                validate present(:bio) {
                    where [
                        AtomicOnly,
                        attribute_equals(:name, "Bill"),
                        changing(:score),
                        compare(:score, greater_than_or_equal_to: 0, less_than_or_equal_to: 10),
                    ]
                    message "you must provide a bio!"
                }
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :bio, :string, public?: true
            attribute :score, :integer, public?: true
            update_timestamp :updated_at
        }
    }
    fn author(input: Map) -> Record {
        ash::create_input(Author, input, ()).unwrap()
    }

    #[test]
    fn conditions_are_negated_together() {
        let run = |input: Map| {
            let ted = author(map! { name: "Ted", score: 0 });
            let changeset = Changeset::for_update(ted, "with_conditional_validation", input, ());
            ash::update(changeset, ())
        };
        assert_error(run(map! { name: "Bill", score: 5 }), "you must provide a bio!");
        let bill = run(map! { name: "Bill", score: 5, bio: "Founder" }).unwrap();
        assert_eq!((bill.value("bio"), bill.value("score")), ("Founder".into(), 5.into()));
        for input in [
            map! { name: "Bill", score: 9000 },
            map! { name: "Bill" },
            map! { name: "Ted", score: 5 },
        ] {
            assert_eq!(run(input).unwrap().value("bio"), Value::Nil);
        }
    }

    #[test]
    fn timestamps_change_with_values_that_can_be_nil() {
        for (before, after, changes) in [
            (None, Some(10), true),
            (Some(5), None, true),
            (None, None, false),
            (Some(5), Some(5), false),
        ] {
            let created = author(map! { name: "fred", score: before });
            let query = Query::new(Author).filter(expr!(id == ^(created.value("id"))));
            let input = map! { score: after };
            let result = ash::bulk_update(query, "update", input, returning());
            let updated = &result.records.expect("records")[0];
            assert_eq!(updated.value("score"), Value::from(after));
            let changed = updated.value("updated_at") != created.value("updated_at");
            assert_eq!(changed, changes, "{before:?} {after:?}");
        }
    }

    resource! {
        pub Task, name: "AtomicTest.Task", domain: TestDomain, data_layer: Ets,
            authorizers: [PolicyAuthorizer];
        ets { private? true }
        policies {
            policy action(:claim) { authorize_if changing_attributes(status: [from: nil]) }
            policy action(:clear) { authorize_if changing_attributes(status: [to: nil]) }
            policy always() { authorize_if always() }
        }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            update :confirm_password {
                accept []
                argument :password, :string
                argument :password_confirmation, :string
                validate confirm(:password, :password_confirmation)
            }
            update :require_a_or_b { accept []  validate data_one_of(:status, ["a", "b"]) }
            update :require_a_or_unset { accept []  validate data_one_of(:status, ["a", nil]) }
            update :claim { accept [:status] }
            update :clear { accept [:status] }
        }
        attributes { uuid_primary_key :id  attribute :status, :string, public?: true }
    }

    #[test]
    fn builtins_compare_with_nil() {
        let passwords = |password: Option<&str>, confirmation: Option<&str>| {
            map! { password: password, password_confirmation: confirmation }
        };
        let cases: [(Option<&str>, &str, Map, &str); 15] = [
            (None, "confirm_password", passwords(Some("x"), Some("x")), "ok"),
            (None, "confirm_password", passwords(Some("x"), Some("y")), "invalid"),
            (None, "confirm_password", passwords(Some("x"), None), "invalid"),
            (None, "confirm_password", passwords(None, Some("x")), "invalid"),
            (None, "confirm_password", passwords(None, None), "ok"),
            (Some("a"), "require_a_or_b", map! {}, "ok"),
            (Some("c"), "require_a_or_b", map! {}, "invalid"),
            (None, "require_a_or_b", map! {}, "invalid"),
            (Some("a"), "require_a_or_unset", map! {}, "ok"),
            (Some("c"), "require_a_or_unset", map! {}, "invalid"),
            (None, "require_a_or_unset", map! {}, "ok"),
            (None, "claim", map! { status: "a" }, "ok"),
            (Some("b"), "claim", map! { status: "a" }, "not updated"),
            (Some("a"), "clear", map! { status: () }, "ok"),
            (Some("a"), "clear", map! { status: "b" }, "forbidden"),
        ];
        for (status, action, input, expected) in cases {
            let opts = opts! { authorize: false };
            let task = ash::create_input(Task, map! { status: status }, opts).unwrap();
            let query = Query::new(Task).filter(expr!(id == ^(task.value("id"))));
            let opts = returning().authorize(true).strategy(&[BulkStrategy::Atomic]);
            let result = ash::bulk_update(query, action, input.clone(), opts);
            let updated = result.records.as_ref().map_or(0, Vec::len);
            let class = result.errors.iter().flatten().next().map(AshError::class);
            let actual = match (result.status, updated, class) {
                (BulkStatus::Success, 1, _) => "ok",
                (BulkStatus::Success, _, _) => "not updated",
                (_, _, Some(ash::ErrorClass::Forbidden)) => "forbidden",
                _ => "invalid",
            };
            assert_eq!(actual, expected, "{status:?} {action} {input:?} {result:?}");
        }
    }
}
