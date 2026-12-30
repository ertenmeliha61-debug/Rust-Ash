//! `documentation/how-to/encrypt-attributes.livemd`

use super::*;
use ash::types::builtin::{EncryptionKey, HmacKey, encryption_keys, hmac_key};
use std::sync::RwLock;

/// Takes the place of the runtime configuration.
static KEYS: RwLock<Vec<&str>> = RwLock::new(vec![]);

/// The first key encrypts, and all of them decrypt.
fn keys() -> Value {
    encryption_keys("guides.encryption_keys", || {
        let keys = KEYS.read().unwrap();
        keys.iter().map(|tag| EncryptionKey::aes_256(*tag, [tag.as_bytes()[1]; 32])).collect()
    })
}
fn lookup_key() -> Value {
    hmac_key("guides.hmac_key", || HmacKey::sha256([9; 32]))
}

domain! {
    pub People;
    resources {
        resource User {
            define :create_user, action: :create, args: [:ssn]
            define :get_user_by_ssn, action: :by_ssn, args: [:ssn], type: :read, get?: true
        }
        resource Note
    }
}
resource! {
    pub User, domain: People, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :ssn, :encrypted {
            constraints keys: keys()
            public? true
            sensitive? true
        }
        attribute :ssn_lookup, :hmac {
            constraints key: lookup_key()
            sensitive? true
        }
        attribute :date_of_birth, :encrypted {
            constraints keys: keys(), inner_type: :date
            public? true
            sensitive? true
        }
        update_timestamp :updated_at
    }
    actions {
        defaults [:read]

        create :create {
            accept [:date_of_birth]
            argument :ssn, :string, allow_nil?: false, sensitive?: true
            change set_attribute(:ssn, arg(:ssn))
            change set_attribute(:ssn_lookup, arg(:ssn))
        }
        read :by_ssn {
            argument :ssn, :string, allow_nil?: false, sensitive?: true
            get? true
            filter expr(ssn_lookup == ^arg(:ssn))
        }
        update :rewrite {
            require_atomic? false
            accept [:ssn, :date_of_birth]
            change atomic_update(:updated_at, expr(updated_at))
        }
    }
}
resource! {
    pub Note, domain: People, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :body, :encrypted {
            constraints keys: keys(), decrypt?: false
            sensitive? true
        }
    }
    actions { defaults [:read, create: [:body]] }
}

/// The keys are global, so there is a single test for all of it.
#[test]
fn encrypted_attributes() {
    *KEYS.write().unwrap() = vec!["v1"];
    let born = expr!(~D[1990-05-17]).to_value().unwrap();
    let user =
        People::create_user("111-11-1111", map! { date_of_birth: born.clone() }, ()).unwrap();
    assert_eq!([&user["ssn"], &user["date_of_birth"]], [&"111-11-1111".into(), &born]);
    assert_eq!(People::get_user_by_ssn("111-11-1111", (), ()).unwrap()["id"], user["id"]);
    assert!(People::get_user_by_ssn("111-11-1112", (), ()).is_err());
    assert!(!format!("{user:?}").contains("111-11-1111"), "{user:?}");

    // They can not be compared
    assert!(ash::read(Query::new(User).sort("ssn"), ()).is_err());
    assert!(ash::read(Query::new(User).filter(expr!(ssn == "111-11-1111")), ()).is_err());
    assert_eq!(ash::count(Query::new(User).filter(expr!(is_nil(ssn))), ()).unwrap(), 0);

    decrypting_on_demand();
    rotating_keys();
}

fn decrypting_on_demand() {
    ash::create(Changeset::for_create(Note, "create", map! { body: "secret" }, ()), ()).unwrap();
    let note = ash::read(Note, ()).unwrap().into_iter().next().unwrap();
    assert!(!format!("{note:?}").contains("secret"), "{note:?}");
    assert_eq!(encrypted(&note["body"]).decrypt().unwrap(), "secret".into());
}
fn encrypted(value: &Value) -> &ash::value::Encrypted {
    match value {
        Value::Encrypted(encrypted) => encrypted,
        other => panic!("not encrypted: {other:?}"),
    }
}

fn rotating_keys() {
    // Add the new key
    *KEYS.write().unwrap() = vec!["v2", "v1"];
    let before = ash::read_one(User, ()).unwrap().unwrap();
    // Write every value again
    let query = Query::new(User).select(&["ssn", "date_of_birth"]);
    for user in ash::stream(query, opts! { authorize: false }).unwrap() {
        let user = user.unwrap();
        let changeset = Changeset::new(&user)
            .put_context("ash_paper_trail_disabled?", true)
            .atomic_update("ssn", user["ssn"].clone())
            .atomic_update("date_of_birth", user["date_of_birth"].clone());
        ash::update(changeset, opts! { action: "rewrite", authorize: false }).unwrap();
    }
    // Remove the old key
    *KEYS.write().unwrap() = vec!["v2"];
    assert_eq!(ash::read_one(User, ()).unwrap().unwrap(), before);
    // The note was not written again
    let notes = ash::read(Note, ()).unwrap();
    assert!(encrypted(&notes[0]["body"]).decrypt().is_err());
}
