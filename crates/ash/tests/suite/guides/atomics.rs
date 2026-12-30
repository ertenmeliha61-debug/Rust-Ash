//! `documentation/topics/actions/update-actions.md`: atomic updates

use super::*;
use crate::support::{see, seen};
use ash::resource::BulkStrategy::*;
use ash::resource::change::{AtomicChange, AtomicValidation, Change};
use ash::resource::validation::Validation;
use ash::types::Atomic;

/// A simplified version of the built in `increment`.
struct Increment {
    attribute: &'static str,
    amount: i64,
}
impl Change for Increment {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let value = changeset.get_data(self.attribute).as_int().unwrap_or(0);
        changeset.change_attribute(self.attribute, value + i128::from(self.amount))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        // Set the requested attribute to its current value (atomic_ref) + the amount
        let value = expr!(^atomic_ref(self.attribute) + ^self.amount);
        Ok(Atomic::Atomic(AtomicChange::set(self.attribute, value)))
    }
}
/// The built in `attribute_equals`.
struct AttributeEquals {
    attribute: &'static str,
    value: Value,
}
impl Validation for AttributeEquals {
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> Result<()> {
        if subject.get_attribute(self.attribute) == self.value {
            return Ok(());
        }
        Err(kw! { field: self.attribute, message: "must equal %{value}", value: self.value.clone() }
            .into())
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        _: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let (name, value) = (self.attribute, &self.value);
        let attribute = expr!(^atomic_ref(name));
        let condition = if value.is_nil() {
            expr!(not is_nil(^attribute))
        } else {
            expr!(is_nil(^attribute) or ^attribute != ^value)
        };
        let message = context.message.as_deref().unwrap_or("must equal %{value}");
        let error = expr!(error(InvalidAttribute, %{
            field: ^name,
            value: ^attribute,
            message: ^message,
            vars: %{field: ^name, value: ^value}
        }));
        let fields = Some(vec![name.into()]);
        Ok(Atomic::Atomic(vec![AtomicValidation { fields, condition, error }]))
    }
}

resource! {
    pub Profile, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :slug, :string
        attribute :score, :integer, default: 1, public?: true
        attribute :content, :union, public?: true, constraints: [
            types: [text: [type: :string], number: [type: :integer]]
        ]
        attribute :tag, Tag, public?: true
    }
    changes {
        change atomic_update(:slug, expr(fragment(slugify, ^atomic_ref(:name)))) {
            where changing(:name)
            on [:update]
        }
    }
    preparations { prepare |query, _| { see(query.action.as_ref().unwrap().name.as_str()); query } }
    actions {
        defaults [:read, create: :*, update: :*]
        read :list_all
        update :add_to_name {
            argument :to_add, :string, allow_nil?: false
            change atomic_update(:name, expr("#{name}_#{^arg(:to_add)}"))
        }
        update :add_twice {
            accept [:name]
            change atomic_update(:name, expr(^atomic_ref(:name) <> "+"))
            change atomic_update(:name, expr(^atomic_ref(:name) <> "+"))
        }
        update :unsafe_increment {
            require_atomic? false
            change |changeset, _| {
                let score = changeset.get_data("score").as_int().unwrap();
                changeset.change_attribute("score", score + 1)
            }
        }
        update :not_atomic {
            change |changeset, _| changeset
        }
        update :increment_score {
            change atomic_update(:score, expr(score + 1))
        }
        update :increment_by_five {
            change (Increment { attribute: "score", amount: 5 })
        }
        update :only_ada {
            accept [:score]
            validate (AttributeEquals { attribute: "name", value: "ada".into() })
        }
        update :only_ada_with_message {
            accept [:score]
            validate (AttributeEquals { attribute: "name", value: "ada".into() }), message: "no ada"
        }
        update :without_upgrade {
            accept [:score]
            // Otherwise it would have to be atomic
            require_atomic? false
            atomic_upgrade? false
        }
        update :upgrade_with_other {
            accept [:score]
            atomic_upgrade_with :list_all
        }
    }
}
// It has a primary key, and therefore may need to use its update action.
resource! {
    pub Tag, embedded: true;
    attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
    actions {
        defaults [:read, :destroy, create: :*]
        update :update {
            primary? true
            accept [:text]
            require_atomic? false
            change |changeset, _| changeset
        }
    }
}
fn slugify(args: &[Value]) -> Value {
    args[0].as_str().map(|name| name.to_lowercase().replace([' ', '_'], "-")).into()
}

fn profile(name: &str) -> Record {
    create(Profile, map! { name: name })
}
fn update(profile: &Record, action: &str, input: Map) -> Result<Record> {
    ash::update_input(profile, input, opts! { action: action })
}

#[test]
fn expressions_and_atomic_refs() {
    let ada = profile("Ada");
    let input = map! { to_add: "Lovelace" };
    let changeset = Changeset::for_update(&ada, "add_to_name", input.clone(), ());
    // Atomics are not stored with other changes
    assert_eq!(changeset.fetch_change("name"), None);
    assert!(changeset.atomics.iter().any(|(name, _)| *name == "name"));
    let updated = ash::update(changeset, ()).unwrap();
    assert_eq!(updated["name"], "Ada_Lovelace".into());
    assert_eq!(updated["slug"], "ada-lovelace".into());
    // The slug only changes with the name
    let updated = update(&updated, "update", map! { score: 3 }).unwrap();
    assert_eq!(updated["slug"], "ada-lovelace".into());
    let updated = update(&updated, "update", map! { name: "Ada L" }).unwrap();
    assert_eq!(updated["slug"], "ada-l".into());
    let updated = update(&updated, "add_twice", map! { name: "x" }).unwrap();
    assert_eq!((&updated["name"], &updated["slug"]), (&"x++".into(), &"x++".into()));

    // This is a fully atomic update.
    let opts = opts! { strategy: &[Atomic], return_records: true, return_errors: true };
    let result = ash::bulk_update(Profile, "add_to_name", input, opts).into_result().unwrap();
    assert_eq!(result.records.unwrap()[0]["slug"], "x++-lovelace".into());
}
#[test]
fn concurrent_updates() {
    let old = profile("a");
    for _ in 0..2 {
        update(&old, "unsafe_increment", map! {}).unwrap();
    }
    assert_eq!(ash::reload(&old, ()).unwrap()["score"], 2.into());
    for _ in 0..2 {
        update(&old, "increment_score", map! {}).unwrap();
    }
    assert_eq!(ash::reload(&old, ()).unwrap()["score"], 4.into());
}
#[test]
fn what_is_not_atomic() {
    let ada = profile("a");
    let error = update(&ada, "not_atomic", map! {}).unwrap_err();
    assert!(error.has_kind(ErrorKind::MustBeAtomic), "{error}");
    // Not all types support being cast atomically
    let input = map! { tag: map! { text: "a" } };
    let opts = opts! { strategy: &[Atomic], return_errors: true };
    let result = ash::bulk_update(Profile, "update", input.clone(), opts);
    let error = result.into_result().unwrap_err();
    assert!(error.has_kind(ErrorKind::NoMatchingBulkStrategy), "{error}");
    let opts = opts! { strategy: &[Atomic, Stream], return_errors: true };
    ash::bulk_update(Profile, "update", input, opts).into_result().unwrap();
    let updated = update(&ada, "update", map! { content: "text" }).unwrap();
    assert_eq!(updated["content"], Value::union("text", "text"));
}
#[test]
fn atomic_callbacks() {
    let ada = profile("ada");
    let opts = || opts! { strategy: &[Atomic], return_records: true, return_errors: true };
    let result = ash::bulk_update(Profile, "increment_by_five", (), opts()).into_result();
    assert_eq!(result.unwrap().records.unwrap()[0]["score"], 6.into());
    assert_eq!(update(&ada, "increment_by_five", map! {}).unwrap()["score"], 11.into());

    let input = || map! { score: 9 };
    ash::bulk_update(Profile, "only_ada", input(), opts()).into_result().unwrap();
    update(&ada, "only_ada", input()).unwrap();
    let ada = update(&ada, "update", map! { name: "bob" }).unwrap();
    for (action, message) in
        [("only_ada", "must equal \"ada\""), ("only_ada_with_message", "no ada")]
    {
        let bulk = ash::bulk_update(Profile, action, input(), opts()).into_result().unwrap_err();
        for error in [update(&ada, action, input()).unwrap_err(), bulk] {
            assert!(error.has_kind(ErrorKind::InvalidAttribute), "{error:?}");
            assert!(error.to_string().contains(message), "{error}");
        }
    }
}
#[test]
fn upgrades() {
    let ada = profile("ada");
    seen();
    for (action, read) in [
        ("only_ada", Some("read")),
        ("without_upgrade", None),
        ("upgrade_with_other", Some("list_all")),
    ] {
        update(&ada, action, map! { score: 3 }).unwrap();
        assert_eq!(seen().first().map(String::as_str), read, "{action}");
    }
}
