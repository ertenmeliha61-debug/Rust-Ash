//! `documentation/topics/resources/{attributes,identities}.md`

use super::*;
use ash::resource::Attribute;

resource! {
    pub Shortcuts, domain: Guides;
    attributes {
        create_timestamp :inserted_at
        update_timestamp :updated_at
        uuid_primary_key :id
        integer_primary_key :number
    }
}
resource! {
    pub Longhand, domain: Guides;
    attributes {
        attribute :inserted_at, :utc_datetime_usec {
            writable? false
            default Value::now
            match_other_defaults? true
            allow_nil? false
        }
        attribute :updated_at, :utc_datetime_usec {
            writable? false
            default Value::now
            update_default Value::now
            match_other_defaults? true
            allow_nil? false
        }
        attribute :id, :uuid {
            writable? false
            public? true
            default ash::uuid::generate
            primary_key? true
            allow_nil? false
        }
        attribute :number, :integer {
            writable? false
            public? true
            generated? true
            primary_key? true
            allow_nil? false
        }
    }
}

#[test]
fn special_attributes_are_shortcuts() {
    let plain = |attribute: &Attribute| {
        let functions = (attribute.default.is_some(), attribute.update_default.is_some());
        (Attribute { default: None, update_default: None, ..attribute.clone() }, functions)
    };
    for name in ["inserted_at", "updated_at", "id", "number"] {
        let [shortcut, longhand] = [Shortcuts::resource(), Longhand::resource()]
            .map(|resource| plain(resource.attribute(Atom::new(name)).unwrap()));
        assert_eq!(shortcut, longhand, "{name}");
    }
}

resource! {
    pub Site, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        create_timestamp :inserted_at
        update_timestamp :updated_at
        attribute :name, :string, public?: true
    }
    identities { identity :unique_name, [:name], pre_check?: true }
}
#[test]
fn timestamps_match_on_create_and_change_on_update() {
    let site = ash::create(Changeset::for_create(Site, "create", (), ()), ()).unwrap();
    assert_eq!(site["inserted_at"], site["updated_at"]);
    let update = Changeset::for_update(&site, "update", map! { name: "a" }, ());
    let updated = ash::update(update, ()).unwrap();
    assert_eq!(updated["inserted_at"], site["inserted_at"]);
    assert!(updated["updated_at"] > site["updated_at"]);
    let update = Changeset::for_update(&updated, "update", map! { name: "a" }, ());
    assert_eq!(ash::update(update, ()).unwrap()["updated_at"], updated["updated_at"]);
}

resource! {
    pub Account, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, update: :*]
        create :create {
            primary? true
            accept :*
            upsert_fields [:name]
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :email, :string, public?: true
        attribute :username, :string, public?: true
        attribute :site, :string, public?: true
        attribute :name, :string, public?: true
        attribute :badge, :integer, public?: true
        attribute :user_id, :integer, public?: true
    }
    identities {
        // If the `email` attribute must be unique across all records
        identity :unique_email, [:email], pre_check?: true
        // If the `username` attribute must be unique for every record with a given `site` value
        identity :special_usernames, [:username, :site], eager_check?: true
        // If the `user_id` field should hold the errors for the uniqueness violation
        identity :unique_badge, [:badge], field_names: [:user_id], pre_check_with: Guides
    }
}
fn account(input: Map) -> Changeset {
    Changeset::for_create(Account, "create", input, ())
}
fn fields(error: &AshError) -> Vec<Value> {
    error
        .errors()
        .iter()
        .flat_map(|error| error.get("fields").unwrap().clone().wrap_list())
        .collect()
}

#[test]
fn get_by_identity() {
    let created =
        ash::create(account(map! { email: "foo", username: "a", site: "x" }), ()).unwrap();
    for key in [map! { email: "foo" }, map! { username: "a", site: "x" }] {
        assert_eq!(ash::get(Account, key, ()).unwrap(), created);
    }
    assert!(ash::get(Account, map! { username: "a" }, ()).is_err());
}

#[test]
fn unique_fields() {
    let first = map! { email: "foo", username: "a", site: "x", badge: 1 };
    ash::create(account(first), ()).unwrap();

    // Checked just before the record is written
    let duplicate = account(map! { email: "foo" });
    assert!(duplicate.valid);
    let error = ash::create(duplicate, ()).unwrap_err();
    assert_eq!(fields(&error), [atom!("email").into()], "{error}");
    let error = ash::create(account(map! { badge: 1 }), ()).unwrap_err();
    assert_eq!(fields(&error), [atom!("user_id").into()], "{error}");

    // Checked when the changeset is built
    let duplicate = account(map! { username: "a", site: "x" });
    assert!(!duplicate.valid);
    assert!(account(map! { username: "a", site: "y" }).valid);
    let other = ash::create(account(map! { username: "a", site: "y" }), ()).unwrap();
    let update = |input| Changeset::for_update(&other, "update", input, ());
    assert!(!update(map! { site: "x" }).valid);
    assert!(update(map! { name: "Zach" }).valid);
}

#[test]
fn ets_needs_to_be_told_how_to_check() {
    let verify = |resource: Resource| resource.verify().map_err(|error| error.to_string());
    resource! {
        pub Unchecked, domain: Guides, data_layer: Ets;
        attributes { uuid_primary_key :id  attribute :name, :string }
        identities { identity :name, [:name] }
    }
    let error = verify(Unchecked::resource()).unwrap_err();
    assert!(error.contains("pre_check"), "{error}");
    resource! {
        pub Grouped, domain: Guides, data_layer: Ets;
        ets { private? true  transaction_group :guides_attributes }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        identities { identity :name, [:name] }
    }
    verify(Grouped::resource()).unwrap();
    let create = || ash::create_input(Grouped, map! { name: "a" }, ());
    create().unwrap();
    let error = create().unwrap_err();
    assert!(error.to_string().contains("has already been taken"), "{error}");
}

#[test]
fn upserts() {
    let first = map! { username: "a", site: "x", name: "Zach" };
    let first = ash::create(account(first), ()).unwrap();
    let upsert = || opts! { upsert: true, upsert_identity: "special_usernames" };
    let input = map! { username: "a", site: "x", name: "Tobey" };
    // The options have to be known when the changeset is built, for the eager check
    assert!(!account(input.clone()).valid);
    let changeset = Changeset::for_create(Account, "create", input, upsert());
    assert!(changeset.valid);
    let second = ash::create(changeset, upsert()).unwrap();
    assert_eq!(second["id"], first["id"]);
    assert_eq!(read(Account, "name"), texts(["Tobey"]));
}
