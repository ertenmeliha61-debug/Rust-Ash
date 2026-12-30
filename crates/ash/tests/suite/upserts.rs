//! Upserts.

use crate::support::{clear, stored, stored_values};
use ash::data_layer::ets::Ets;
use ash::prelude::*;
use ash::resource::UpsertFields;

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}

resource! {
    pub Product, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :upsert_variants {
            require_atomic? false
            argument :variants, {:array, :map}, allow_nil?: false
            change manage_relationship(:variants,
                on_lookup: :ignore,
                on_no_match: :create,
                on_match: :update,
                use_identities: [:_primary_key, :sku])
        }
        create :upsert { upsert? true  upsert_identity :unique_name  upsert_fields {:replace, [:name]} }
        create :upsert_condition {
            upsert? true
            upsert_identity :unique_name
            upsert_condition expr(other == ^actor(:name))
        }
    }
    changes {
        change |changeset, _context| changeset.after_action(|_, record| {
            ash::load(record, "variants", Opts::new().lazy(true))
        })
    }
    identities { identity :unique_name, [:name], pre_check_with: Blog }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :other, :string, public?: true
    }
    relationships { has_many :variants, Variant, public?: true }
}
resource! {
    pub Variant, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    identities { identity :sku, [:sku], pre_check_with: Blog }
    attributes {
        uuid_primary_key :id
        attribute :sku, :string, allow_nil?: false, public?: true
        attribute :color, :string, public?: true
    }
    relationships { belongs_to :product, Product, allow_nil?: false, public?: true }
}

fn product(action: &str, other: &str, opts: Opts) -> ash::Result<Record> {
    let input = map! { name: "fred", other: other };
    ash::create(Changeset::for_create(Product, action, input, opts), ())
}
fn fields(names: &[&str]) -> Vec<Atom> {
    names.iter().map(|name| Atom::new(name)).collect()
}

#[test]
fn children_are_matched_by_an_identity() {
    let parent = ash::create_input(Product, map! {}, ()).unwrap();
    for color in ["Red", "Blue"] {
        let input = map! { variants: [map! { sku: "SOME_SKU", color: color }] };
        let changeset = Changeset::for_update(&parent, "upsert_variants", input, ());
        let variants = ash::update(changeset, ()).unwrap().related_list("variants");
        assert_eq!(variants.len(), 1);
        assert_eq!(variants[0]["color"], Value::from(color));
    }
    assert_eq!(stored(Variant::resource()).len(), 1);
}

#[test]
fn only_the_chosen_fields_are_replaced() {
    let except = |names: &[&str]| UpsertFields::ReplaceAllExcept(fields(names));
    let cases = [
        (None, "old"),
        (Some(UpsertFields::ReplaceAll), "new"),
        (Some(UpsertFields::Fields(fields(&["name"]))), "old"),
        (Some(UpsertFields::Replace(fields(&["name"]))), "old"),
        (Some(except(&["other"])), "old"),
        (Some(except(&["name"])), "new"),
    ];
    for (upsert_fields, expected) in cases {
        clear(Product::resource());
        let first = product("upsert", "old", Opts::new()).unwrap();
        assert_eq!(first["other"], Value::from("old"));
        let opts = Opts { upsert_fields: upsert_fields.clone(), ..Opts::new() };
        let second = product("upsert", "new", opts).unwrap();
        assert_eq!(second["other"], Value::from(expected), "{upsert_fields:?}");
        assert_eq!(stored(Product::resource()).len(), 1);
    }
}

#[test]
fn conditions_can_refer_to_the_actor() {
    let actor = |name: &str| Opts::new().actor(map! { name: name });
    let run = |opts: Opts| product("upsert_condition", "george", opts);
    // The condition has to be known before anybody knows whether there is a record
    let error = run(Opts::new()).unwrap_err();
    assert!(error.has_kind(ErrorKind::ActionRequiresActor), "{error}");
    assert!(run(actor("george")).is_ok());
    assert!(run(actor("george")).is_ok());
    assert_eq!(run(actor("bob")).unwrap_err().class(), ErrorClass::Invalid);
    assert_eq!(run(Opts::new()).unwrap_err().class(), ErrorClass::Invalid);

    let never = Opts::new().upsert(true).upsert_identity("unique_name");
    let result = product("create", "new", never.upsert_condition(expr!(false)));
    assert!(result.unwrap_err().has_kind(ErrorKind::StaleRecord));
    assert_eq!(stored_values(Product::resource(), "other"), ["george".into()]);
}

#[test]
fn atomics_apply_to_existing_records() {
    let run = || {
        let opts = Opts::new().upsert(true).upsert_identity("unique_name");
        let changeset = Changeset::for_create(Product, "create", map! { name: "fred" }, opts)
            .atomic_update("name", expr!(name <> " bar"));
        ash::create(changeset, ()).unwrap()
    };
    let (first, second) = (run(), run());
    assert_eq!(first["name"], Value::from("fred"));
    assert_eq!((&second["name"], &second["id"]), (&"fred bar".into(), &first["id"]));
}

// ------------------------------------------------------------------------------- Case insensitive keys

resource! {
    pub Contact, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        attribute :email, :ci_string, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :note, :string, public?: true
    }
}
resource! {
    pub Member, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    identities { identity :unique_email, [:email], pre_check_with: Blog }
    attributes {
        uuid_primary_key :id
        attribute :email, :ci_string, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :note, :string, public?: true
    }
}
resource! {
    pub KeyOnly, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { attribute :name, :string, primary_key?: true, allow_nil?: false, public?: true }
}

/// The exact spelling, name and note of a record.
fn spelling(record: &Record) -> [String; 3] {
    ["email", "name", "note"].map(|field| record[field].to_string())
}

#[test]
fn wildcards_leave_the_key_alone() {
    let all_except = |names: &[&str]| UpsertFields::ReplaceAllExcept(fields(names));
    let explicit = || UpsertFields::Replace(fields(&["email", "name"]));
    for (resource, identity) in
        [(Contact::resource(), None), (Member::resource(), Some("unique_email"))]
    {
        let first = map! { email: "Alice@Example.com", name: "1", note: "1" };
        ash::create_input(resource, first, ()).unwrap();
        let run = |version: &str, at_build: bool, upsert_fields: UpsertFields| {
            let mut opts = Opts::new().upsert(true);
            if let Some(identity) = identity {
                opts = opts.upsert_identity(identity);
            }
            let fields = Opts::new().upsert_fields(upsert_fields);
            let (build, run) =
                if at_build { (fields, opts) } else { (Opts::new(), opts.or(fields)) };
            let input = map! { email: "alice@example.com", name: version, note: version };
            let record =
                ash::create(Changeset::for_create(resource, "create", input, build), run).unwrap();
            spelling(&record)
        };
        // The identity may only be known when the action runs.
        assert_eq!(run("2", true, all_except(&["id"])), ["Alice@Example.com", "2", "2"]);
        assert_eq!(run("3", false, all_except(&["id", "note"])), ["Alice@Example.com", "3", "2"]);
        assert_eq!(run("4", false, explicit()), ["alice@example.com", "4", "2"]);
        assert_eq!(stored(resource).len(), 1);

        let bulk = |email: &str, version: &str, upsert_fields: UpsertFields| {
            let opts = Opts::new().upsert(true).upsert_fields(upsert_fields).return_records(true);
            let opts = Opts { upsert_identity: identity.map(Atom::new), ..opts };
            let input = map! { email: email, name: version };
            let result = ash::bulk_create([input], resource, "create", opts);
            spelling(&result.records.unwrap()[0])
        };
        let kept = bulk("ALICE@example.com", "5", all_except(&["id", "note"]));
        assert_eq!(kept, ["alice@example.com", "5", "2"]);
        let replaced = bulk("ALICE@example.com", "6", explicit());
        assert_eq!(replaced, ["ALICE@example.com", "6", "2"]);
    }
}

#[test]
fn resources_can_consist_of_their_key() {
    let opts = || Opts::new().upsert(true).upsert_fields(UpsertFields::ReplaceAll);
    for _ in 0..2 {
        let record = ash::create_input(KeyOnly, map! { name: "elixir" }, opts()).unwrap();
        assert_eq!(record["name"], Value::from("elixir"));
        let opts = opts().return_records(true);
        let result = ash::bulk_create([map! { name: "elixir" }], KeyOnly, "create", opts);
        assert_eq!(result.records.unwrap()[0]["name"], Value::from("elixir"));
    }
    assert_eq!(stored(KeyOnly::resource()).len(), 1);
}
