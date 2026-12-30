//! `usage-rules/actions.md`

use super::*;
use crate::support::{see, seen};
use ash::resource::BulkStrategy::*;
use ash::resource::change::{AtomicChange, AtomicValidation, Change};
use ash::resource::validation::Validation;
use ash::types::Atomic;

/// Makes validations atomic, so that they work correctly with direct database operations.
struct IsEven {
    attribute: &'static str,
}
impl Validation for IsEven {
    fn init(&self) -> Result<()> {
        if self.attribute.is_empty() {
            return Err("attribute must have a name!".into());
        }
        Ok(())
    }
    // This is optional, but useful to have in addition to validation
    // so you get early feedback for validations that can otherwise
    // only run in the data layer
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> Result<()> {
        match subject.get_attribute(self.attribute).as_int() {
            Some(value) if value % 2 != 0 => {
                Err(kw! { field: self.attribute, message: "must be an even number" }.into())
            }
            _ => Ok(()),
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        _: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let name = self.attribute;
        let message = context.message.as_deref().unwrap_or("must be an even number");
        Ok(Atomic::Atomic(vec![AtomicValidation {
            // the list of attributes that are involved in the validation
            fields: Some(vec![name.into()]),
            // the condition that should cause the error
            // here we refer to the new value or the current value
            condition: expr!(rem(^atomic_ref(name), 2) != 0),
            // the error expression
            error: expr!(error(InvalidAttribute, %{
                field: ^name,
                // the value that caused the error
                value: ^atomic_ref(name),
                // the message to display
                message: ^message,
                vars: %{field: ^name}
            })),
        }]))
    }
}
struct SlugifyTitle;
impl Change for SlugifyTitle {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        match changeset.get_attribute("title").as_str() {
            Some(title) => {
                let slug = title.to_lowercase().replace(' ', "-");
                changeset.change_attribute("slug", slug)
            }
            None => changeset,
        }
    }
}
struct IncrementVersion;
impl Change for IncrementVersion {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        // Fallback for non-atomic execution
        let current = changeset.get_attribute("version").as_int().unwrap_or(0);
        changeset.change_attribute("version", current + 1)
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        // Atomic implementation - runs in the database
        Ok(Atomic::Atomic(AtomicChange::set("version", expr!((version || 0) + 1))))
    }
}
/// A change with lifecycle hooks to handle complex multi-step operations.
struct ProcessOrder;
impl Change for ProcessOrder {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset
            .before_transaction(|changeset| {
                see("reserve inventory");
                Ok(changeset)
            })
            .before_action(|changeset| {
                changeset.change_attribute("processed_at", ash::UtcDateTime::now())
            })
            .after_action(|_, result| {
                see("update stock levels");
                Ok(result)
            })
            .after_transaction(|_, result| {
                see(if result.is_ok() { "confirmation" } else { "issue notice" });
                result
            })
    }
}
/// Guards external calls in the same hook phase.
struct EnsureCustomerActive;
impl Change for EnsureCustomerActive {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.before_transaction(|changeset| {
            if changeset.context.has_name("inactive") {
                return Ok(changeset.add_error("the customer is not active"));
            }
            Ok(changeset)
        })
    }
}

resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :string }
    actions { defaults [:read] }
}
resource! {
    pub Post, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :body, :string, public?: true
        attribute :slug, :string
        attribute :status, :atom, public?: true
        attribute :age, :integer, public?: true
        attribute :number, :integer, public?: true
        attribute :version, :integer
        attribute :view_count, :integer, default: 0
        attribute :visible, :boolean, default: true, public?: true
        attribute :contact_method, :string, public?: true
        attribute :phone_number, :string, public?: true
        attribute :joined_at, :utc_datetime_usec
        attribute :updated_at, :utc_datetime_usec
        attribute :processed_at, :utc_datetime_usec
        create_timestamp :created_at
    }
    relationships {
        belongs_to :creator, User
        has_many :items, Item { public? true }
    }
    validations {
        // Multiple actions
        validate negate(attribute_equals(:title, "forbidden")), on: [:create, :update]
    }
    changes {
        change set_attribute(:updated_at, expr(now())), on: :update
        change manage_relationship(:items, type: :append), on: [:create], where: action_is(:with_items)
    }
    actions {
        default_accept [:title, :body, :status, :age, :number]
        defaults [:read, :destroy, create: :*, update: :*]

        create :sign_up {
            // Built-in validations with custom messages
            validate compare(:age, greater_than_or_equal_to: 18) {
                message "You must be at least 18 years old"
            }
            validate match(:title, "@")
            validate one_of(:status, [:active, :inactive, :pending])
            change set_attribute(:joined_at, expr(now()))   // Only for this action
            change set_attribute(:status, :pending)
        }
        create :with_contact {
            accept [:contact_method, :phone_number]
            // Conditional validations with where clauses
            validate present(:phone_number) {
                where [present(:contact_method), attribute_equals(:contact_method, "phone")]
            }
        }
        create :related {
            argument :actor, :string
            change relate_actor(:creator) {
                where present(:actor)
            }
        }
        create :with_items {
            argument :items, {:array, :map}
        }
        create :slugified { change SlugifyTitle }
        create :order { change EnsureCustomerActive  change ProcessOrder }

        update :even { validate (IsEven { attribute: "number" }) }
        update :increment_version { change IncrementVersion }
        update :increment_views {
            // fully atomic, no need to disable
            change atomic_update(:view_count, expr(view_count + 1))
        }
        update :with_after_hooks {
            change after_action(|_, record, _| { see("after_action"); Ok(record) })
            change after_transaction(|_, result, _| { see("after_transaction"); result })
        }
        update :with_before_hook {
            change before_action(|changeset, _| changeset)
        }
        update :late_validation {
            require_atomic? false
            validate present(:title), before_action?: true
        }

        read :recent {
            prepare build(sort: [created_at: :desc], limit: 1)
            prepare set_context(|query| Ok(map! { limited: query.limit.is_some() }))
        }
        read :listed {
            argument :include_hidden, :boolean, default: false
            // Conditional preparations with where clauses
            prepare build(filter: [visible: true]) {
                where argument_equals(:include_hidden, false)
            }
            // skip preparation if prior validations failed
            validate argument_in(:include_hidden, [true, false])
            prepare |query, _| { see("expensive"); query } {
                only_when_valid? true
            }
        }
    }
}
resource! {
    pub Item, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :post, Post }
    actions { defaults [:read, update: :*] }
}

fn new(action: &str, input: Map) -> Result<Record> {
    ash::create_input(Post, input, opts! { action: action })
}
fn update(post: &Record, action: &str, input: Map) -> Result<Record> {
    ash::update_input(post, input, opts! { action: action })
}

#[test]
fn validations() {
    let input = map! { title: "a@b", age: 18, status: atom!("active") };
    let post = new("sign_up", input.clone()).unwrap();
    assert_eq!(post["status"], atom!("pending").into());
    assert!(matches!(post["joined_at"], Value::DateTime(_)));
    let error = new("sign_up", input.clone().with("age", 17)).unwrap_err();
    assert!(error.to_string().contains("You must be at least 18 years old"), "{error}");
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert!(new("sign_up", input.clone().with("title", "a")).is_err());
    assert!(new("sign_up", input.with("status", atom!("other"))).is_err());

    assert!(new("with_contact", map! {}).is_ok());
    assert!(new("with_contact", map! { contact_method: "mail" }).is_ok());
    assert!(new("with_contact", map! { contact_method: "phone" }).is_err());
    let input = map! { contact_method: "phone", phone_number: "123" };
    assert!(new("with_contact", input).is_ok());

    assert!(new("create", map! { title: "forbidden" }).is_err());
    assert!(update(&post, "update", map! { title: "forbidden" }).is_err());
}
#[test]
fn atomic_validations() {
    let post = new("create", map! { number: 1 }).unwrap();
    assert_eq!(update(&post, "even", map! { number: 2 }).unwrap()["number"], 2.into());
    for strategy in [Atomic, Stream] {
        let opts = opts! { strategy: &[strategy], return_errors: true };
        let result = ash::bulk_update(Post, "even", map! { number: 3 }, opts);
        let error = result.into_result().unwrap_err();
        assert!(error.to_string().contains("must be an even number"), "{error}");
        assert_eq!(error.errors()[0].get_field(), Some("number".into()));
    }
    assert_eq!(ash::reload(&post, ()).unwrap()["number"], 2.into());

    let untitled = new("create", map! {}).unwrap();
    assert!(Changeset::for_update(&untitled, "late_validation", (), ()).valid);
    assert!(update(&untitled, "late_validation", map! {}).is_err());
}
#[test]
fn preparations() {
    for (title, visible) in [("a", true), ("b", false)] {
        create(Post, map! { title: title, visible: visible });
    }
    assert_eq!(read(Query::new(Post).for_read("recent", (), ()), "title"), texts(["b"]));
    let query = Query::new(Post).for_read("recent", (), ());
    assert_eq!(query.context["limited"], true.into());
    let listed = |hidden: bool| {
        let query = Query::new(Post).for_read("listed", map! { include_hidden: hidden }, ());
        read_sorted(query, "title")
    };
    assert_eq!(listed(false), texts(["a"]));
    assert_eq!(listed(true), texts(["a", "b"]));
    seen();
    assert!(!Query::new(Post).for_read("listed", map! { include_hidden: "x" }, ()).valid);
    assert_eq!(seen(), [""; 0]);
}
#[test]
fn changes() {
    let user = create(User, map! { name: "ada" });
    let related = |input: Map| {
        let opts = opts! { action: "related", actor: &user };
        ash::create_input(Post, input, opts).unwrap()["creator_id"].clone()
    };
    assert_eq!(related(map! { actor: "yes" }), user["id"]);
    assert_eq!(related(map! {}), Value::Nil);

    let item = create(Item, map! {});
    let items = list![map! { id: item["id"].clone() }];
    let post = new("with_items", map! { items: items }).unwrap();
    assert_eq!(ash::reload(&item, ()).unwrap()["post_id"], post["id"]);

    let slugified = new("slugified", map! { title: "Hello World" }).unwrap();
    assert_eq!(slugified["slug"], "hello-world".into());

    assert_eq!(post["updated_at"], Value::Nil);
    let updated = update(&post, "update", map! { body: "x" }).unwrap();
    assert!(matches!(updated["updated_at"], Value::DateTime(_)));
}
#[test]
fn lifecycle_hooks() {
    let order = new("order", map! { title: "a" }).unwrap();
    assert!(!order["processed_at"].is_nil());
    assert_eq!(seen(), ["reserve inventory", "update stock levels", "confirmation"]);
    let opts = opts! { action: "order", context: map! { inactive: true } };
    let error = ash::create_input(Post, (), opts).unwrap_err();
    assert!(error.to_string().contains("the customer is not active"), "{error}");
    assert_eq!(seen(), ["issue notice"]);
}
#[test]
fn atomic_changes() {
    let post = new("create", map! {}).unwrap();
    for version in 1..=2 {
        let updated = update(&post, "increment_version", map! {}).unwrap();
        assert_eq!(updated["version"], version.into());
        let updated = update(&post, "increment_views", map! {}).unwrap();
        assert_eq!(updated["view_count"], version.into());
    }
    // These hooks don't prevent atomic execution
    update(&post, "with_after_hooks", map! {}).unwrap();
    assert_eq!(seen(), ["after_action", "after_transaction"]);
    for strategy in [Atomic, AtomicBatches, Stream] {
        let opts = || opts! { strategy: &[strategy], return_errors: true };
        ash::bulk_update(Post, "with_after_hooks", (), opts()).into_result().unwrap();
        assert_eq!(seen(), ["after_action", "after_transaction"], "{strategy:?}");
        let many = [(&post, map! { title: "x" }), (&post, map! { title: "y" })];
        let result = ash::update_many(many, Post, "with_after_hooks", opts());
        result.into_result().unwrap();
        let expected = ["after_action", "after_action", "after_transaction", "after_transaction"];
        let mut called = seen();
        called.sort();
        assert_eq!(called, expected, "{strategy:?}");
    }
    let error = update(&post, "with_before_hook", map! {}).unwrap_err();
    assert!(error.has_kind(ErrorKind::MustBeAtomic), "{error}");
}
