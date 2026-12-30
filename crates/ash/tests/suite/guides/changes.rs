//! `documentation/topics/resources/changes.md`

use super::*;
use ash::resource::ActionType;
use ash::resource::change::{AtomicChange, Change};
use ash::types::Atomic;

/// Replaces white space with dashes, in one attribute.
pub struct Slugify {
    attribute: Atom,
}
fn slug(value: &Value) -> String {
    value.to_string().split_whitespace().collect::<Vec<_>>().join("-")
}
impl Change for Slugify {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        match changeset.fetch_change(self.attribute) {
            Some(value) if !value.is_nil() => {
                changeset.force_change_attribute(self.attribute, slug(&value))
            }
            _ => changeset,
        }
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        let slug = |values: &[Value]| slug(&values[0]);
        let value = expr!(fragment(slug, ^atomic_ref(self.attribute)));
        Ok(Atomic::Atomic(AtomicChange::set(self.attribute, value)))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, context: &Context) -> Vec<Changeset> {
        // Here we could run queries or do common work required for a given batch of changesets.
        changesets.into_iter().map(|changeset| self.change(changeset, context)).collect()
    }
    fn has_batch_change(&self) -> bool {
        true
    }
}

resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string }
}
resource! {
    pub Document, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :title, :string, public?: true
        attribute :foo, :string, public?: true
        attribute :committed_at, :utc_datetime_usec
        attribute :version, :integer, default: 1
    }
    relationships { belongs_to :owner, User }
    actions {
        default_accept :*
        defaults [:read, :destroy]
        create :create {
            primary? true
            argument :slugify, :boolean, default: false
            change {Slugify, attribute: :name}
            change {Slugify, attribute: :foo} { where [argument_equals(:slugify, true)] }
        }
        update :update {
            primary? true
            change {Slugify, attribute: :name}
        }
        update :inline {
            require_atomic? false
            change |changeset, _context| {
                changeset.force_change_attribute("foo", "inline")
            }
        }
    }
    changes {
        change relate_actor(:owner, allow_nil?: true)
        // Set `committed_at` to the current timestamp when the action is called
        change set_attribute(:committed_at, Value::now)
        // Optimistic lock using the `version` attribute
        change optimistic_lock(:version), on: [:create, :update, :destroy]
        change {Slugify, attribute: :title}, on: :create
    }
}

fn create_document(input: Map) -> Record {
    ash::create(Changeset::for_create(Document, "create", input, ()), ()).unwrap()
}

#[test]
fn builtin_changes() {
    let user = create(User, map! { name: "Zach" });
    let before = Value::now();
    let options = opts! { actor: user.clone() };
    let changeset = Changeset::for_create(Document, "create", map! { name: "a" }, options);
    let document = ash::create(changeset, ()).unwrap();
    assert_eq!(document["owner_id"], user["id"]);
    assert!(document["committed_at"] >= before);
    // A record starts with the default, which the lock increments
    assert_eq!(document["version"], 2.into());

    let update = |document: &Record| {
        ash::update(Changeset::for_update(document, "update", map! { name: "b" }, ()), ())
    };
    let updated = update(&document).unwrap();
    assert_eq!(updated["version"], 3.into());
    let error = update(&document).unwrap_err();
    assert!(error.find(ErrorKind::StaleRecord).is_some(), "{error}");
    let destroy =
        |document: &Record| ash::destroy(Changeset::for_destroy(document, "destroy", (), ()), ());
    let error = destroy(&document).unwrap_err();
    assert!(error.find(ErrorKind::StaleRecord).is_some(), "{error}");
    destroy(&updated).unwrap();
}

#[test]
fn custom_changes() {
    let input = map! { name: "a  b c", title: "d e", foo: "f g" };
    let document = create_document(input.clone());
    assert_eq!(document["name"], "a-b-c".into());
    assert_eq!(document["title"], "d-e".into());
    assert_eq!(document["foo"], "f g".into());
    let document = create_document(input.with("slugify", true));
    assert_eq!(document["foo"], "f-g".into());

    // Atomically, and the global change is only for creates
    let input = map! { name: "x y", title: "x y" };
    let updated = ash::update(Changeset::for_update(&document, "update", input, ()), ()).unwrap();
    assert_eq!(updated["name"], "x-y".into());
    assert_eq!(updated["title"], "x y".into());
    let updated = ash::update(Changeset::for_update(updated, "inline", (), ()), ()).unwrap();
    assert_eq!(updated["foo"], "inline".into());

    // In batches
    let inputs = ["1 2", "3 4"].map(|name| map! { name: name });
    let options = opts! { return_errors: true };
    let result = ash::bulk_create(inputs.to_vec(), Document, "create", options);
    assert!(result.is_success(), "{result:?}");
    let query = Query::new(Document).filter(expr!(name in ["1-2", "3-4"]));
    assert_eq!(ash::count(query, ()).unwrap(), 2);
}

#[test]
fn invalid_options() {
    struct NotEmpty(&'static str);
    impl Change for NotEmpty {
        fn init(&self) -> Result<()> {
            if self.0.is_empty() {
                return Err("attribute must be a name!".into());
            }
            Ok(())
        }
    }
    resource! {
        pub Broken, domain: Guides;
        attributes { uuid_primary_key :id }
        actions { create :create { change NotEmpty("") } }
    }
    let error = Broken::try_resource().unwrap_err();
    assert!(error.to_string().contains("attribute must be a name!"), "{error}");
}

/// Sets a field on create, and increments it on update.
struct Counter {
    attribute: Atom,
}
impl Change for Counter {
    fn has_change(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        let attribute = self.attribute;
        Ok(Atomic::Atomic(match changeset.action_type {
            ActionType::Create => AtomicChange::set_on_create(attribute, expr!(10 + 1)),
            _ => AtomicChange::set(attribute, expr!(^atomic_ref(attribute) + 1)),
        }))
    }
}
/// Sets the time only on insert, and increments the counter on update.
struct CountUpserts;
impl Change for CountUpserts {
    fn has_change(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        let counter = atom!("count");
        Ok(Atomic::Atomic(AtomicChange {
            atomic_sets: vec![
                (atom!("created_at"), expr!(now()).into()),
                (atom!("score"), expr!(^atomic_ref(counter) + 10).into()),
            ],
            atomics: vec![(counter, expr!(^atomic_ref(counter) + 1).into())],
            ..Default::default()
        }))
    }
}
/// Adds a hook, and says so when it is used atomically.
struct WithHook {
    before: bool,
}
impl Change for WithHook {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        if self.before {
            changeset.before_action(|changeset| changeset.force_change_attribute("count", 100))
        } else {
            changeset.after_action(|_, record| Ok(record.with("count", 200)))
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        let changeset = self.change(changeset.clone(), context);
        Ok(Atomic::Atomic(AtomicChange::changeset(changeset)))
    }
}
/// Does nothing when it runs atomically.
struct Unnecessary;
impl Change for Unnecessary {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.force_change_attribute("score", -1)
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
}

resource! {
    pub Page, domain: Guides, data_layer: Ets;
    // The data layer enforces identities in transactions, so they need no `pre_check?`
    ets { private? true  transaction_group :pages }
    attributes {
        uuid_primary_key :id
        attribute :url, :string, public?: true
        attribute :count, :integer, default: 0
        attribute :score, :integer
        attribute :created_at, :utc_datetime_usec
    }
    identities { identity :url, [:url] }
    actions {
        default_accept :*
        defaults [:read]
        create :create { change {Counter, attribute: :count} }
        create :visit { upsert? true  upsert_identity :url  change CountUpserts }
        create :count {
            upsert? true
            upsert_identity :url
            change atomic_update(:count, expr(^atomic_ref(:count) + 1))
        }
        update :increment { change {Counter, attribute: :count}  change Unnecessary }
        update :after { change {WithHook, before: false} }
        update :before { change {WithHook, before: true} }
        update :before_in_code { require_atomic? false  change {WithHook, before: true} }
    }
}

#[test]
fn atomic_changes() {
    let page = Changeset::for_create(Page, "create", map! { url: "a" }, ());
    let page = ash::create(page, ()).unwrap();
    assert_eq!(page["count"], 11.into());
    let update = |name: &str| ash::update(Changeset::for_update(&page, name, (), ()), ());
    // Refers to the stored value, not to the one of the record
    let incremented = update("increment").unwrap();
    assert_eq!([&incremented["count"], &incremented["score"]], [&12.into(), &Value::Nil]);
    assert_eq!(update("increment").unwrap()["count"], 13.into());

    assert_eq!(update("after").unwrap()["count"], 200.into());
    let error = update("before").unwrap_err();
    assert!(error.find(ErrorKind::MustBeAtomic).is_some(), "{error}");
    assert_eq!(update("before_in_code").unwrap()["count"], 100.into());
}

#[test]
fn atomic_upserts() {
    let visit = || {
        let changeset = Changeset::for_create(Page, "visit", map! { url: "a" }, ());
        ash::create(changeset, ()).unwrap()
    };
    let first = visit();
    assert_eq!([&first["count"], &first["score"]], [&0.into(), &10.into()]);
    assert!(!first["created_at"].is_nil());
    let second = visit();
    assert_eq!(second["count"], 1.into());
    assert_eq!(second["created_at"], first["created_at"]);
    assert_eq!(visit()["count"], 2.into());

    let counted = Changeset::for_create(Page, "count", map! { url: "a" }, ());
    assert_eq!(ash::create(counted, ()).unwrap()["count"], 3.into());
}
