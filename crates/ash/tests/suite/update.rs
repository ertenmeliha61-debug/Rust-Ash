//! Update actions, atomic or not.

use crate::support::{AdminByRecord, AtomicOnly, assert_error, see, seen, stored, stored_values};
use ash::Context;
use ash::changeset::{ManageOpts, ManageType, OnLookup, OnMatch};
use ash::data_layer::ets::Ets;
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::resource::change::{AtomicChange, Change};
use ash::types::Atomic;

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}

/// Adds hooks whose name says how the changeset was built.
struct AddHooks;
impl AddHooks {
    fn add(changeset: Changeset, how: &'static str) -> Changeset {
        changeset
            .after_action(move |_, record| {
                see(format!("after_action {how}"));
                Ok(record)
            })
            .after_transaction(move |_, result| {
                see(format!("after_transaction {how}"));
                result
            })
    }
}
impl Change for AddHooks {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        AddHooks::add(changeset, "change")
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(AddHooks::add(changeset.clone(), "atomic"))))
    }
}
/// Adds a before action hook, which is not possible atomically.
struct BeforeActionInAtomic;
impl Change for BeforeActionInAtomic {
    fn name(&self) -> Atom {
        Atom::new("BeforeActionInAtomic")
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.before_action(|changeset| {
            see("before_action");
            changeset
        })
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(self.change(changeset.clone(), context))))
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
    fn atomic(&self, _: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        Err(AshError::invalid_attribute("score", "nope"))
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
    fn atomic(&self, _: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::set("score", "not a number")))
    }
}
struct FailingAfterAction;
impl Change for FailingAfterAction {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.after_action(|_, _| Err::<Record, _>("after action failed".into()))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(self.change(changeset.clone(), context))))
    }
}

resource! {
    pub Author, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: [:name, :score]]
        update :only_allow_name { accept [:name] }
        update :duplicate_name {
            accept [:name]
            require_atomic? false
            change |changeset, _context| match changeset.fetch_change("name") {
                Some(name) => changeset.change_attribute("name", format!("{name}{name}")),
                None => changeset,
            }
        }
        update :manual_update {
            accept []
            manual |changeset, _context| {
                let data = changeset.data_record().unwrap();
                let nested = Changeset::for_update(data, "update", map! {}, ());
                ash::update(nested.force_change_attribute("name", "manual"), ())
            }
        }
        update :with_validation {
            accept [:name]
            validate attribute_equals(:name, "fred")
            validate compare(:score, greater_than_or_equal_to: 0, less_than_or_equal_to: 10)
        }
        update :with_partially_atomic_validation {
            accept [:name]
            argument :match?, :boolean, allow_nil?: false
            validate match(:name, "[a-z]+") { where argument_equals(:match?, true) }
        }
        update :increment_score {
            accept []
            change increment(:score, amount: 1, overflow_limit: 5) { always_atomic? true }
        }
        update :update_if_no_bio { accept [:name]  change filter(expr(is_nil(bio))) }
        update :require_no_bio { accept []  validate attribute_equals(:bio, nil) }
        update :require_bio { accept []  validate attribute_does_not_equal(:bio, nil) }
        update :require_hello_bio { accept []  validate attribute_equals(:bio, "hello") }
        update :forbid_hello_bio { accept []  validate attribute_does_not_equal(:bio, "hello") }
        update :change_if_no_bio {
            accept []
            change set_attribute(:name, "changed") { where attribute_equals(:bio, nil) }
        }
        update :change_if_bio {
            accept []
            change set_attribute(:name, "changed") { where attribute_does_not_equal(:bio, nil) }
        }
        update :change_if_hello_bio {
            accept []
            change set_attribute(:name, "changed") { where attribute_equals(:bio, "hello") }
        }
        update :change_unless_hello_bio {
            accept []
            change set_attribute(:name, "changed") { where attribute_does_not_equal(:bio, "hello") }
        }
        update :hooks { accept [:name]  change AddHooks }
        update :hooks_not_atomic { accept [:name]  require_atomic? false  change AddHooks }
        update :before_action { accept []  change BeforeActionInAtomic  change atomic_update(:score, expr(score + 1)) }
        update :before_action_not_atomic {
            accept []
            require_atomic? false
            change BeforeActionInAtomic
            change atomic_update(:score, expr(score + 1))
        }
        update :slow {
            require_atomic? false
            change before_action(|changeset, _context| {
                std::thread::sleep(std::time::Duration::from_millis(200));
                changeset
            })
        }
        update :fail_around {
            accept [:name]
            require_atomic? false
            change |changeset, _context| changeset.around_action(|_, _| Err("around the action".into()))
        }
        update :panic_around {
            accept [:name]
            require_atomic? false
            change |changeset, _context| changeset.around_action(|_, _| panic!("around the action"))
        }
        destroy :slow_destroy {
            require_atomic? false
            change before_action(|changeset, _context| {
                std::thread::sleep(std::time::Duration::from_millis(200));
                changeset
            })
        }
        update :error_in_atomic { accept []  change ErrorInAtomic  change atomic_update(:score, expr(score + 1)) }
        update :set_uncastable { accept []  change UncastableAtomic }
        update :relate_actor { accept []  change relate_actor(:owner) }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :bio, :string, public?: true
        attribute :score, :integer, public?: true
        update_timestamp :updated_at
    }
    relationships {
        belongs_to :owner, Author
        has_one :profile, Profile, destination_attribute: :author_id, public?: true
        has_many :posts, Post, destination_attribute: :author_id, public?: true
    }
}
resource! {
    pub Profile, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :set_nilable {
            accept [:nilable]
            require_atomic? false
            atomic_upgrade? true
            require_attributes [:nilable]
        }
        update :set_private_attribute_to_nil {
            accept []
            change set_attribute(:non_nil, nil, set_when_nil?: true)
        }
        update :set_private_attribute_from_arg {
            accept []
            argument :private, :string
            change set_attribute(:private, ^arg(:private))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :bio, :string, allow_nil?: false, public?: true
        attribute :non_nil, :string, allow_nil?: false, default: "non_nil", public?: true
        attribute :nilable, :string, public?: true
        attribute :private, :string, default: "non_nil", public?: true
    }
    relationships { belongs_to :author, Author, public?: true }
}
resource! {
    pub PostLink, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { attribute :type, :string, public?: true }
    relationships {
        belongs_to :source_post, Post, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, Post, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub Post, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :update_atomic { require_atomic? true }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :contents, :string, public?: true
        attribute :score, :decimal, public?: true
    }
    calculations {
        calculate :reload_context, :term, |records, context| {
            Ok(vec![Value::from(context.source_context.clone()); records.len()])
        }
    }
    relationships {
        belongs_to :author, Author, public?: true
        many_to_many :related_posts, Post,
            through: PostLink,
            source_attribute_on_join_resource: :source_post_id,
            destination_attribute_on_join_resource: :destination_post_id,
            public?: true
    }
}
resource! {
    pub Book, domain: Blog, data_layer: Ets;
    resource { atomic_validation_default_target_attribute :title }
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :validation_with_update {
            validate compare(:year, greater_than_or_equal_to: 2000)
            change atomic_update(:year, expr(year + 1))
        }
        update :validation_without_update {
            accept [:title, :year]
            validate compare(:year, greater_than_or_equal_to: 2000)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :year, :integer, public?: true
    }
}
resource! {
    pub Order, domain: Blog, data_layer: Ets;
    ets { private? true  transaction_group :update_orders }
    actions {
        defaults [:read, create: [:state]]
        update :other { accept []  require_atomic? false }
        update :pay { accept []  change set_attribute(:state, :paid)  change FailingAfterAction }
        update :pay_without_transaction {
            accept []
            transaction? false
            change set_attribute(:state, :paid)
            change FailingAfterAction
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :state, :atom, allow_nil?: false, default: :open, public?: true
    }
}

fn author(input: Map) -> Record {
    ash::create_input(Author, input, ()).unwrap()
}
fn post(title: &str) -> Record {
    ash::create_input(Post, map! { title: title }, ()).unwrap()
}
fn run(record: &Record, action: &str, input: Map) -> ash::Result<Record> {
    ash::update(Changeset::for_update(record, action, input, ()), ())
}
fn append_and_remove() -> ManageOpts {
    ManageOpts::of_type(ManageType::AppendAndRemove)
}
/// Finds a stored record again.
fn reread(record: &Record) -> Record {
    let key = record.primary_key();
    stored(record.resource).into_iter().find(|r| r.primary_key() == key).expect("it exists")
}

// --------------------------------------------------------------------------------- Simple updates

#[test]
fn updates_the_stored_record() {
    let updated = run(&post("foo"), "update", map! { title: "bar", contents: "foo" }).unwrap();
    assert_eq!((&updated["title"], &updated["contents"]), (&"bar".into(), &"foo".into()));
    assert_eq!(reread(&updated)["title"], Value::from("bar"));
}

#[test]
fn update_defaults_only_apply_when_something_changes() {
    let fred = author(map! { name: "fred" });
    let same = run(&fred, "update", map! { name: "fred" }).unwrap();
    assert_eq!(same["updated_at"], fred["updated_at"]);
    let george = run(&fred, "update", map! { name: "george" }).unwrap();
    assert!(george["updated_at"] > fred["updated_at"]);
}

#[test]
fn fields_without_a_known_value_can_be_updated() {
    let stored = ash::create_input(Post, map! { title: "a", score: 0 }, ()).unwrap();
    let not_loaded = Record::new(Post::resource())["author"].clone();
    assert!(not_loaded.is_not_loaded());
    let unknown = stored.with("score", not_loaded);
    let updated = run(&unknown, "update", map! { title: "b", score: 1 }).unwrap();
    assert!(updated["score"].loose_eq(&Value::decimal(1)), "{:?}", updated["score"]);
}

#[test]
fn hidden_fields_can_be_updated() {
    let stored = ash::create_input(Post, map! { title: "a", score: 0 }, ()).unwrap();
    let hidden = Value::ForbiddenField(std::sync::Arc::new(ash::value::ForbiddenField {
        field: Atom::new("score"),
        kind: ash::value::NotLoadedType::Attribute,
        original_value: Value::Nil,
    }));
    let updated = run(&stored.with("score", hidden), "update", map! { title: "b", score: 1 });
    assert!(updated.unwrap()["score"].loose_eq(&Value::decimal(1)));
}

#[test]
fn values_that_must_not_be_nil() {
    let profile = ash::create_input(Profile, map! { bio: "foobar" }, ()).unwrap();
    let error = run(&profile, "update", map! { bio: "" });
    assert_error(error, "attribute bio is required");
    let error = run(&profile, "set_private_attribute_to_nil", map! {});
    assert_error(error, "attribute non_nil is required");
    for atomic_upgrade in [true, false] {
        let changeset = Changeset::for_update(&profile, "set_nilable", map! { nilable: () }, ());
        let opts = Opts::new().atomic_upgrade(atomic_upgrade);
        assert_error(ash::update(changeset, opts), "nilable is required");
    }
    // Also when the changeset was built for another action.
    let changeset = Changeset::for_update(&profile, "update", map! { bio: "foobar" }, ());
    let result = ash::update(changeset, Opts::new().action("set_private_attribute_to_nil"));
    assert_error(result, "attribute non_nil is required");
    let updated =
        run(&profile, "set_private_attribute_from_arg", map! { private: "blah" }).unwrap();
    assert_eq!(updated["private"], Value::from("blah"));
}

#[test]
fn manual_updates_replace_the_data_layer() {
    let updated = run(&author(map! { name: "auto" }), "manual_update", map! {}).unwrap();
    assert_eq!(updated["name"], Value::from("manual"));
    assert_eq!(reread(&updated)["name"], Value::from("manual"));

    let changeset = Changeset::for_update(author(map! { name: "auto" }), "update", map! {}, ());
    let updated = ash::update(changeset, Opts::new().action("manual_update")).unwrap();
    assert_eq!(updated["name"], Value::from("manual"));
}

#[test]
fn only_accepted_attributes_can_be_set() {
    let fred = author(map! { name: "fred" });
    assert!(run(&fred, "only_allow_name", map! { name: "joe" }).is_ok());
    assert_error(run(&fred, "only_allow_name", map! { bio: "bio" }), "No such input `bio`");
}

#[test]
fn changes_run() {
    let updated = run(&author(map! { name: "fred" }), "duplicate_name", map! { name: "joe" });
    assert_eq!(updated.unwrap()["name"], Value::from("joejoe"));
}

#[test]
fn unselected_attributes_are_not_loaded() {
    let changeset =
        Changeset::for_update(post("foo"), "update", map! { title: "bar", contents: "foo" }, ())
            .select(&["title"]);
    let updated = ash::update(changeset, ()).unwrap();
    assert_eq!(updated["title"], Value::from("bar"));
    assert!(updated["contents"].is_not_loaded());
}

#[test]
fn records_that_are_gone_are_stale() {
    let gone = post("foo");
    ash::destroy(&gone, ()).unwrap();
    for atomic_upgrade in [true, false] {
        let changeset = Changeset::for_update(&gone, "update", map! { title: "bar" }, ());
        let error = ash::update(changeset, Opts::new().atomic_upgrade(atomic_upgrade)).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    }
}

#[test]
fn loads_see_the_context_of_the_action() {
    for action in ["update", "update_atomic"] {
        let context = map! { caller: "value", shared: map! { tag: "shared" } };
        let changeset = Changeset::for_update(
            post("title"),
            action,
            map! { title: "new" },
            Opts::new().context(context),
        );
        let updated = ash::update(changeset, Opts::new().load("reload_context")).unwrap();
        let seen = updated["reload_context"].clone();
        assert_eq!(seen.field("caller"), Value::from("value"));
        assert_eq!(seen.field("shared").field("tag"), Value::from("shared"));
        assert!(seen.field("data_layer").field("use_atomic_update_data?").is_nil());
    }
}

#[test]
fn loaded_relationships_stay_loaded() {
    let fred = author(map! { name: "fred" });
    let changeset = Changeset::new(Post).change_attribute("title", "a").manage_relationship(
        "author",
        &fred,
        append_and_remove(),
    );
    ash::create(changeset, ()).unwrap();
    let fred = ash::load(fred, "posts", ()).unwrap();
    assert_eq!(fred.related_list("posts").len(), 1);
    let updated = run(&fred, "update", map! { name: "george" }).unwrap();
    assert_eq!(updated.related_list("posts").len(), 1);

    let changeset = Changeset::for_update(&updated, "update", map! { name: "ron" }, ());
    let loaded = ash::update(changeset, Opts::new().load("posts")).unwrap();
    assert_eq!(loaded.related_list("posts").len(), 1);
}

// ---------------------------------------------------------------------------------------- Atomics

#[test]
fn atomics_can_be_added_to_a_changeset() {
    let changeset =
        Changeset::for_update(author(map! { name: "fred" }), "only_allow_name", map! {}, ())
            .atomic_update("name", expr!(name <> " weasley"));
    assert_eq!(ash::update(changeset, ()).unwrap()["name"], Value::from("fred weasley"));
}

fn fully_atomic(resource: Resource, action: &str, input: Map) -> Atomic<Changeset> {
    let action = resource.action(action).unwrap();
    Changeset::fully_atomic(resource, action, input, ()).unwrap()
}

#[test]
fn validations_are_checked_as_early_as_possible() {
    let resource = Author::resource();
    let Atomic::Atomic(changeset) =
        fully_atomic(resource, "with_validation", map! { name: "fred weasly" })
    else {
        panic!()
    };
    assert!(!changeset.valid);
    // The condition decides whether the validation has to be atomic at all.
    let input = map! { name: "fred" };
    assert!(
        matches!(fully_atomic(resource, "with_validation", input), Atomic::Atomic(c) if c.valid)
    );
    for (matches, atomic) in [(false, true), (true, false)] {
        let input = map! { "match?": matches };
        let built = fully_atomic(resource, "with_partially_atomic_validation", input);
        assert_eq!(matches!(built, Atomic::Atomic(_)), atomic);
    }
}

#[test]
fn validations_become_part_of_an_attribute() {
    let resource = Book::resource();
    let targets = |action: &str| match fully_atomic(resource, action, map! {}) {
        Atomic::Atomic(changeset) => {
            changeset.atomics.iter().map(|(name, _)| *name).collect::<Vec<_>>()
        }
        Atomic::NotAtomic(reason) => panic!("{reason}"),
    };
    assert_eq!(targets("validation_with_update"), [Atom::new("year")]);
    assert_eq!(targets("validation_without_update"), [Atom::new("title")]);

    let book = |year: i64| ash::create_input(Book, map! { title: "a", year: year }, ()).unwrap();
    for (action, year) in [("validation_with_update", 2021), ("validation_without_update", 2020)] {
        assert_eq!(run(&book(2020), action, map! {}).unwrap()["year"], Value::from(year));
        let error = run(&book(1960), action, map! {}).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Invalid);
    }
    let input = map! { title: "Updated" };
    let updated = run(&book(2020), "validation_without_update", input).unwrap();
    assert_eq!(updated["title"], Value::from("Updated"));
}

#[test]
fn filters_of_changes_and_callers_are_applied() {
    let update = |record: &Record, name: Option<&str>| {
        let changeset = Changeset::new(record);
        let changeset = match name {
            Some(name) => changeset.filter(expr!(name == ^name)),
            None => changeset,
        };
        let changeset =
            Changeset::for_update(changeset, "update_if_no_bio", map! { name: "george" }, ());
        ash::update(changeset, ())
    };
    let with_bio = author(map! { name: "fred", bio: "a bio" });
    assert!(update(&with_bio, None).unwrap_err().has_kind(ErrorKind::StaleRecord));
    assert_eq!(reread(&with_bio)["name"], Value::from("fred"));
    let fred = author(map! { name: "fred" });
    assert!(update(&fred, Some("george")).unwrap_err().has_kind(ErrorKind::StaleRecord));
    assert_eq!(update(&fred, Some("fred")).unwrap()["name"], Value::from("george"));
}

#[test]
fn the_timeout_is_kept() {
    let timeout = |changeset: &Changeset, opts: Opts| {
        let opts = opts.return_notifications(true);
        let (_, notifications) =
            ash::update_returning_notifications(changeset.clone(), opts).unwrap();
        notifications[0].changeset.as_ref().unwrap().timeout
    };
    let fred = author(map! { name: "fred" });
    let changeset = Changeset::for_update(fred, "only_allow_name", map! { name: "ron" }, ());
    assert_eq!(timeout(&changeset, Opts::new().timeout(500)), Some(500));
    let changeset = changeset.timeout(Some(1000));
    assert_eq!(timeout(&changeset, Opts::new()), Some(1000));
    assert_eq!(timeout(&changeset, Opts::new().timeout(500)), Some(500));
}

#[test]
fn updates_and_destroys_can_time_out() {
    let fred = author(map! { name: "fred" });
    let opts = || Opts::new().timeout(20);
    let changeset = Changeset::for_update(&fred, "slow", map! { name: "ron" }, ());
    let error = assert_error(ash::update(changeset, opts()), "Author.slow timed out after 20ms");
    assert!(error.has_kind(ErrorKind::Timeout));
    let changeset = Changeset::for_destroy(&fred, "slow_destroy", (), opts());
    assert_error(ash::destroy(changeset, ()), "Author.slow_destroy timed out after 20ms");
}

#[test]
fn increments_wrap_around() {
    let mut fred = author(map! { name: "fred", score: 0 });
    for expected in [1, 2, 3, 4, 5, 1] {
        fred = run(&fred, "increment_score", map! {}).unwrap();
        assert_eq!(fred["score"], Value::from(expected));
    }
    let changeset = Changeset::for_update(&fred, "increment_score", map! {}, ());
    let updated = ash::update(changeset, Opts::new().authorize(true)).unwrap();
    assert_eq!(updated["score"], Value::from(2));
    // The value in the data layer counts, not the one that was read before.
    let old = author(map! { score: 0 });
    run(&old, "increment_score", map! {}).unwrap();
    assert_eq!(run(&old, "increment_score", map! {}).unwrap()["score"], Value::from(2));
}

#[test]
fn comparisons_with_nil_work_atomically() {
    let expected: &[(Option<&str>, &str, Option<&str>)] = &[
        (Some("hello"), "require_no_bio", None),
        (None, "require_no_bio", Some("fred")),
        (Some("hello"), "require_bio", Some("fred")),
        (None, "require_bio", None),
        (Some("hello"), "change_if_no_bio", Some("fred")),
        (None, "change_if_no_bio", Some("changed")),
        (Some("hello"), "change_if_bio", Some("changed")),
        (None, "change_if_bio", Some("fred")),
        (Some("hello"), "require_hello_bio", Some("fred")),
        (Some("other"), "require_hello_bio", None),
        (None, "require_hello_bio", None),
        (Some("hello"), "forbid_hello_bio", None),
        (Some("other"), "forbid_hello_bio", Some("fred")),
        (None, "forbid_hello_bio", Some("fred")),
        (Some("hello"), "change_if_hello_bio", Some("changed")),
        (Some("other"), "change_if_hello_bio", Some("fred")),
        (None, "change_if_hello_bio", Some("fred")),
        (Some("hello"), "change_unless_hello_bio", Some("fred")),
        (Some("other"), "change_unless_hello_bio", Some("changed")),
        (None, "change_unless_hello_bio", Some("changed")),
    ];
    for (bio, action, name) in expected {
        let fred = author(map! { name: "fred", bio: *bio });
        let result = ash::bulk_update(
            Query::new(Author).filter(expr!(id == ^(fred["id"].clone()))),
            *action,
            map! {},
            Opts::new().return_records(true).return_errors(true),
        );
        let updated = result.records.as_ref().and_then(|r| r.first()).map(|r| r["name"].clone());
        assert_eq!(updated, name.map(Value::from), "{bio:?} {action} {:?}", result.errors);
    }
}

#[test]
fn actions_that_require_atomicity_fail_without_it() {
    let fred = author(map! { name: "fred", score: 0 });
    let Atomic::NotAtomic(reason) = fully_atomic(Author::resource(), "before_action", map! {})
    else {
        panic!()
    };
    assert!(reason.contains("BeforeActionInAtomic") && reason.contains("before_action"));
    let error = assert_error(run(&fred, "before_action", map! {}), "must be performed atomically");
    assert!(error.has_kind(ErrorKind::MustBeAtomic));
    assert!(seen().is_empty());

    let updated = run(&fred, "before_action_not_atomic", map! {}).unwrap();
    assert_eq!(updated["score"], Value::from(1));
    assert_eq!(seen(), ["before_action"]);
}

resource! {
    pub WithConditions, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, create: [:title]]
        update :validated {
            accept [:title]
            validate present(:title), where: [|_subject, _context| Ok(())]
        }
        update :changed {
            accept [:title]
            change set_attribute(:title, "changed"), where: [|_subject, _context| Ok(())]
        }
        update :without_condition {
            accept [:title]
            validate present(:title)
            change set_attribute(:title, "changed")
        }
        update :not_atomic {
            accept [:title]
            require_atomic? false
            validate present(:title), where: [|_subject, _context| Ok(())]
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
}

#[test]
fn conditions_have_to_be_atomic_as_well() {
    // The verifiers of the definition know that.
    let warnings = WithConditions::resource().verification().warnings.join("\n");
    for (action, warned) in [
        ("validated", true),
        ("changed", true),
        ("without_condition", false),
        ("not_atomic", false),
    ] {
        let text = format!("WithConditions.{action}` cannot be done atomically");
        assert_eq!(warnings.contains(&text), warned, "{warnings}");
    }
    assert!(warnings.contains("`[Ash.Resource.Validation.Function]`"), "{warnings}");

    let record = ash::create_input(WithConditions, map! { title: "a" }, ()).unwrap();
    for action in ["validated", "changed"] {
        let error = run(&record, action, map! { title: "b" }).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Framework);
        assert_eq!(error.errors()[0].kind(), ErrorKind::MustBeAtomic);
        let reason = error.errors()[0].get("reason").unwrap().to_string();
        let expected = "Ash.Resource.Validation.Function does not implement `atomic`";
        assert!(reason.contains(expected), "{reason}");
    }
    assert_eq!(reread(&record)["title"], Value::from("a"));
    let updated = run(&record, "not_atomic", map! { title: "b" }).unwrap();
    assert_eq!(updated["title"], Value::from("b"));
}

#[test]
fn errors_of_atomic_changes_are_returned() {
    let fred = author(map! { score: 0 });
    assert_error(run(&fred, "error_in_atomic", map! {}), "nope");
    let error = run(&fred, "set_uncastable", map! {}).unwrap_err();
    assert_eq!(error.errors()[0].get_field(), Some(Atom::new("score")));
    assert_eq!(reread(&fred)["score"], Value::from(0));
}

#[test]
fn relate_actor_works_atomically() {
    let maker = author(map! { name: "maker" });
    let made = author(map! { name: "made" });
    let changeset =
        Changeset::for_update(&made, "relate_actor", map! {}, Opts::new().actor(&maker));
    ash::update(changeset, ()).unwrap();
    assert_eq!(reread(&made)["owner_id"], maker["id"]);
}

#[test]
fn hooks_run_in_the_order_they_were_added() {
    for (action, how) in [("hooks", "atomic"), ("hooks_not_atomic", "change")] {
        let hook = |name: &'static str| {
            move |_: &Changeset, record: Record| {
                see(format!("after_action {name}"));
                Ok(record)
            }
        };
        let transaction_hook = |name: &'static str| {
            move |_: &Changeset, result: ash::Result<Record>| {
                see(format!("after_transaction {name}"));
                result
            }
        };
        let changeset = Changeset::new(author(map! { name: "before" }))
            .after_action(hook("added_before"))
            .after_action_first(hook("prepended_before"))
            .after_transaction(transaction_hook("added_before"))
            .after_transaction_first(transaction_hook("prepended_before"));
        let changeset = Changeset::for_update(changeset, action, map! { name: "after" }, ())
            .after_action_first(hook("prepended"))
            .after_action(hook("appended"))
            .after_transaction_first(transaction_hook("prepended"))
            .after_transaction(transaction_hook("appended"));
        ash::update(changeset, ()).unwrap();
        let names = ["prepended", "prepended_before", "added_before", how, "appended"];
        let expected: Vec<String> = ["after_action", "after_transaction"]
            .iter()
            .flat_map(|kind| names.iter().map(move |name| format!("{kind} {name}")))
            .collect();
        assert_eq!(seen(), expected, "{action}");
    }
}

#[test]
fn errors_of_hooks_around_the_action_fail_bulk_updates() {
    let fred = author(map! { name: "fred" });
    let run = |action: &str| {
        let opts = opts! { strategy: &[ash::resource::BulkStrategy::Stream], return_errors: true };
        ash::bulk_update(Author, action, map! { name: "george" }, opts).into_result()
    };
    let error = assert_error(run("fail_around"), "around the action");
    assert_eq!(error.class(), ErrorClass::Invalid);
    let panic = std::panic::catch_unwind(|| run("panic_around")).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"around the action"));
    assert_eq!(reread(&fred)["name"], Value::from("fred"));
}

#[test]
fn after_action_errors_roll_back() {
    let pay = |action: &str, opts: Opts| {
        let order = ash::create_input(Order, map! {}, ()).unwrap();
        let changeset = Changeset::for_update(&order, action, map! {}, ());
        assert_error(ash::update(changeset, opts), "after action failed");
        reread(&order)["state"].clone()
    };
    assert_eq!(pay("pay", Opts::new()), Value::atom("open"));
    assert_eq!(pay("pay", Opts::new().rollback_on_error(false)), Value::atom("paid"));
    assert_eq!(pay("pay_without_transaction", Opts::new()), Value::atom("paid"));
}

#[test]
fn errors_of_the_data_layer_always_roll_back() {
    let order = ash::create_input(Order, map! {}, ()).unwrap();
    // Depends on the record, so that only the data layer finds out.
    let failing = expr!(if state == :open {
        error(^ErrorKind::InvalidAttribute, %{field: :state, message: "no"})
    } else {
        state
    });
    let changeset = Changeset::for_update(&order, "other", map! {}, ())
        .atomic_update("state", failing)
        .before_action(|changeset| {
            ash::create_input(Order, map! {}, ()).unwrap();
            changeset
        });
    assert_error(ash::update(changeset, Opts::new().rollback_on_error(false)), "no");
    assert_eq!(stored(Order::resource()).len(), 1);
}

// ---------------------------------------------------------------------------------- Relationships

fn manage(record: &Record, name: &str, input: Value, opts: ManageOpts) -> Record {
    ash::update(Changeset::new(record).manage_relationship(name, input, opts), ()).unwrap()
}

#[test]
fn many_to_many_relationships() {
    let (first, second, third) = (post("a"), post("b"), post("c"));
    let updated = manage(&first, "related_posts", list![&second, &third], append_and_remove());
    let related = updated.related_list("related_posts");
    ash::assert_stripped_eq!(related, vec![reread(&second), reread(&third)]);
    assert_eq!(stored(PostLink::resource()).len(), 2);
    let updated = manage(&updated, "related_posts", list![&third], append_and_remove());
    assert_eq!(updated.related_list("related_posts").len(), 1);
    assert_eq!(stored_values(PostLink::resource(), "destination_post_id"), [third["id"].clone()]);
}

#[test]
fn direct_control_of_many_to_many_relationships() {
    let opts = || ManageOpts::of_type(ManageType::DirectControl);
    let changeset = Changeset::for_create(Post, "create", map! { title: "title" }, ())
        .manage_relationship("related_posts", list![map! { title: "title0" }], opts());
    let created = ash::create(changeset, ()).unwrap();
    let related = created.related_list("related_posts")[0].clone();
    let input = list![map! { title: "title3", id: &related["id"] }, map! { title: "title1" }];
    manage(&created, "related_posts", input, opts());
    let titles = stored_values(Post::resource(), "title");
    assert_eq!(titles, ["title", "title1", "title3"].map(Value::from));
}

#[test]
fn join_records_get_their_own_input() {
    let (first, second, third) = (post("a"), post("b"), post("c"));
    let with_type = |record: &Record, type_: &str| {
        let mut record = record.clone();
        record.put_metadata("join_keys", map! { type: type_ });
        record
    };
    let input = list![with_type(&second, "a"), with_type(&third, "b")];
    let updated = manage(&first, "related_posts", input, append_and_remove());
    assert_eq!(stored_values(PostLink::resource(), "type"), ["a", "b"].map(Value::from));
    let opts = ManageOpts {
        on_match: OnMatch::Update,
        on_lookup: OnLookup::Relate,
        ..append_and_remove()
    };
    let input = list![with_type(&second, "c"), with_type(&third, "d")];
    manage(&updated, "related_posts", input, opts);
    assert_eq!(stored_values(PostLink::resource(), "type"), ["c", "d"].map(Value::from));
}

#[test]
fn has_one_relationships_are_replaced() {
    let profile = |bio: &str| ash::create_input(Profile, map! { bio: bio }, ()).unwrap();
    let (first, second) = (profile("best dude"), profile("second best dude"));
    let fred = author(map! { name: "fred" });
    let fred = manage(&fred, "profile", Value::from(&first), append_and_remove());
    let fred = manage(&fred, "profile", Value::from(&second), append_and_remove());
    let related = fred.related("profile").unwrap().clone();
    ash::assert_stripped_eq!(related, second.clone().with("author_id", fred.value("id")));
    assert!(reread(&first)["author_id"].is_nil());
    assert_eq!(reread(&second)["author_id"], fred["id"]);
}

#[test]
fn has_many_relationships_are_replaced() {
    let (first, second) = (post("a"), post("b"));
    let fred = author(map! { name: "fred" });
    let fred = manage(&fred, "posts", list![&first], append_and_remove());
    // Primary keys are enough.
    let fred = manage(&fred, "posts", list![&second["id"]], append_and_remove());
    ash::assert_stripped_eq!(fred.related_list("posts"), vec![reread(&second)]);
    assert!(reread(&first)["author_id"].is_nil());
    assert_eq!(reread(&second)["author_id"], fred["id"]);
    // What is related already stays.
    let fred = manage(&fred, "posts", list![&second, &first], append_and_remove());
    assert_eq!(fred.related_list("posts").len(), 2);
    assert_eq!(stored_values(Post::resource(), "author_id"), vec![fred["id"].clone(); 2]);
}

#[test]
fn belongs_to_relationships_are_replaced_and_cleared() {
    let (first, second) = (author(map! { name: "a" }), author(map! { name: "b" }));
    let post = manage(&post("a"), "author", Value::from(&first), append_and_remove());
    let post = manage(&post, "author", Value::from(&second), append_and_remove());
    assert_eq!(post.related("author").unwrap()["id"], second["id"]);
    assert_eq!(reread(&post)["author_id"], second["id"]);
    let post = manage(&post, "author", Value::Nil, append_and_remove());
    assert!(post["author"].is_nil() && post["author_id"].is_nil());
    assert!(reread(&post)["author_id"].is_nil());
}

// ----------------------------------------------------------------------------------- Authorization

domain! {
    pub AlwaysAuthorize;
    authorization { authorize :always }
    resources { allow_unregistered? true }
}
resource! {
    pub Guarded, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    validations { validate AtomicOnly, on: [:update] }
    policies {
        policy action_type([:create, :read]) { authorize_if always() }
        policy action_type(:update) { authorize_if AdminByRecord }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
resource! {
    /// The field policies make an update read the record that it wrote again.
    pub AlwaysGuarded, domain: AlwaysAuthorize, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :update { primary? true  require_atomic? true }
    }
    policies { policy always() { authorize_if always() } }
    field_policies { field_policy :* { authorize_if always() } }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
}

#[test]
fn updates_are_authorized() {
    let record = ash::create_input(Guarded, map! { name: "bar" }, ()).unwrap();
    let update = |admin: bool, atomic_upgrade: bool| {
        let changeset = Changeset::for_update(&record, "update", map! { name: "foo" }, ());
        let opts = Opts::new().actor(map! { admin: admin }).authorize(true);
        ash::update(changeset, opts.atomic_upgrade(atomic_upgrade))
    };
    for atomic_upgrade in [true, false] {
        let error = update(false, atomic_upgrade).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
        assert_eq!(reread(&record)["name"], Value::from("bar"));
    }
    for atomic_upgrade in [true, false] {
        assert_eq!(update(true, atomic_upgrade).unwrap()["name"], Value::from("foo"));
    }
}

#[test]
fn internal_updates_of_a_domain_that_always_authorizes() {
    let internal = || {
        let private = map! { "internal?": true };
        Opts::new().authorize(false).context(map! { private: private })
    };
    let record = ash::create_input(AlwaysGuarded, map! { title: "title" }, internal()).unwrap();
    let changeset = Changeset::for_update(&record, "update", map! { title: "new" }, internal());
    assert_eq!(ash::update(changeset, ()).unwrap()["title"], Value::from("new"));
    // Only internal actions can do without.
    let result = ash::create_input(AlwaysGuarded, map! {}, Opts::new().authorize(false));
    assert!(result.is_err());
}
