//! Encrypted and hashed values.

use super::*;
use ash::expr::Expr;
use ash::types::builtin::{EncryptionKey, HmacKey, encryption_keys, hmac_key, read_compatibility};
use ash::types::new_type::{NewTypeBase, NewTypeDef, NewTypeOverrides};
use ash::types::{Atomic, StorageStability, StorageType};
use ash::{Atom, atom, comparable};
use std::cmp::Ordering;

mod encrypted {
    use super::*;

    fn v1() -> Value {
        encryption_keys("types_scalar.v1", || vec![EncryptionKey::aes_256("v1", [1; 32])])
    }
    /// Encrypts with a new key, and still decrypts with the old one.
    fn v2() -> Value {
        encryption_keys("types_scalar.v2", || {
            vec![EncryptionKey::aes_128("v2", [2; 16]), EncryptionKey::aes_256("v1", [1; 32])]
        })
    }
    fn constraints(more: Keyword) -> Keyword {
        init("encrypted", kw! { keys: v1() }.merge(&more))
    }
    fn bytes(value: &Value) -> &[u8] {
        let Value::Binary(bytes) = value else { panic!("{value:?} is not a binary") };
        bytes
    }

    #[test]
    fn keys_are_required() {
        assert!(init_error("encrypted", kw! {}).contains("required :keys option not found"));
    }

    #[test]
    fn storage() {
        let stability = |constraints| types::storage_stability(&"encrypted".into(), &constraints);
        assert_eq!(stability(constraints(kw! {})), StorageStability::Runtime);
        assert_eq!(stability(constraints(kw! { "decrypt?": false })), StorageStability::Opaque);
        let storage = types::storage_type(&"encrypted".into(), &constraints(kw! {}));
        assert_eq!(storage, StorageType::Binary);
        let acts_as = |constraints| types::acts_as(&"encrypted".into(), &constraints);
        assert_eq!(acts_as(constraints(kw! {})), Some("string".into()));
        assert_eq!(acts_as(constraints(kw! { "decrypt?": false })), None);
    }

    #[test]
    fn atomic_updates_check_the_constraints() {
        let inner = kw! { inner_type: "integer", inner_constraints: Value::from(kw! { max: 5 }) };
        let constraints = constraints(inner);
        let cast =
            |value: i64| types::cast_atomic(&"encrypted".into(), Expr::value(value), &constraints);
        assert_eq!(cast(5), Ok(Atomic::Atomic(Expr::value(5))));
        assert!(cast(6).is_err());
    }

    #[test]
    fn round_trip() {
        let constraints = constraints(kw! {});
        assert_eq!(cast("encrypted", "secret", &constraints), Ok("secret".into()));
        assert!(cast("encrypted", 1, &constraints).is_err());
        let dumped = dump("encrypted", "secret", &constraints).unwrap();
        assert!(!bytes(&dumped).windows(6).any(|window| window == b"secret"));
        assert_ne!(dump("encrypted", "secret", &constraints).unwrap(), dumped);
        assert_eq!(load("encrypted", dumped, &constraints), Ok("secret".into()));
        for f in [dump, load, dump_embedded, load_embedded, cast] {
            assert_eq!(f("encrypted", Value::Nil, &constraints), Ok(Value::Nil));
        }
        let no_keys = kw! { keys: encryption_keys("types_scalar.no_keys", Vec::new) };
        assert!(dump("encrypted", "secret", &no_keys).is_err());
        assert_eq!(dump("encrypted", Value::Nil, &no_keys), Ok(Value::Nil));
        let embedded = dump_embedded("encrypted", "secret", &constraints).unwrap();
        assert!(matches!(embedded, Value::Str(_)));
        // The same bytes, as Base64
        let decoded = load_embedded("binary", embedded.clone(), &kw! {}).unwrap();
        assert!(!bytes(&decoded).windows(6).any(|window| window == b"secret"));
        assert_eq!(load("encrypted", decoded, &constraints), Ok("secret".into()));
        assert_eq!(load_embedded("encrypted", embedded, &constraints), Ok("secret".into()));
        let array = TypeRef::array("encrypted");
        let of_array = types::init(&array, kw! { items: Value::from(kw! { keys: v1() }) }).unwrap();
        let dumped = types::dump_to_native(&array, list!["a", "b"], &of_array).unwrap();
        assert_eq!(types::cast_stored(&array, dumped, &of_array), Ok(list!["a", "b"]));
    }

    #[test]
    fn changed_values_are_rejected() {
        let constraints = constraints(kw! {});
        let dumped = dump("encrypted", "secret", &constraints).unwrap();
        for position in [0, 2, 5, bytes(&dumped).len() - 1] {
            let mut changed = bytes(&dumped).to_vec();
            changed[position] ^= 1;
            let result = load("encrypted", Value::binary(changed), &constraints);
            assert_eq!(result, Err(TypeError::Invalid), "byte {position}");
        }
        for garbage in ["garbage", "", "\u{1}"] {
            assert_eq!(load("encrypted", garbage, &constraints), Err(TypeError::Invalid));
        }
    }

    #[test]
    fn keys_can_be_rotated() {
        let old = constraints(kw! {});
        let new = constraints(kw! { keys: v2() });
        let dumped = dump("encrypted", "secret", &old).unwrap();
        assert_eq!(load("encrypted", dumped, &new), Ok("secret".into()));
        let dumped = dump("encrypted", "secret", &new).unwrap();
        assert!(bytes(&dumped).starts_with(b"\x01\x02v2"));
        assert_eq!(load("encrypted", dumped, &old), Err(TypeError::Invalid));
    }

    #[test]
    fn inner_types() {
        let inner = |type_: &str, of_inner: Keyword| {
            constraints(kw! { inner_type: Atom::new(type_), inner_constraints: of_inner })
        };
        let integers = inner("integer", kw! { max: 10 });
        assert_eq!(cast("encrypted", "5", &integers), Ok(5.into()));
        assert_eq!(apply("encrypted", 5, &integers), Ok(5.into()));
        assert!(apply("encrypted", 11, &integers).is_err());
        assert!(types::matches_type(&"encrypted".into(), &5.into(), &integers));
        assert!(!types::matches_type(&"encrypted".into(), &"5".into(), &integers));
        let dumped = dump("encrypted", 5, &integers).unwrap();
        // The JSON of the value is encrypted
        assert_eq!(load("encrypted", dumped.clone(), &constraints(kw! {})), Ok("5".into()));
        assert_eq!(load("encrypted", dumped, &integers), Ok(5.into()));

        let maps = inner("map", kw! { fields: kw!{ count: kw!{ type: "integer" } } });
        let value = Value::from(ash::map! { count: 1 });
        let given = cast("encrypted", ash::map! { ("count"): "1" }, &maps).unwrap();
        assert_eq!(apply("encrypted", given, &maps), Ok(value.clone()));
        assert!(cast("encrypted", "a", &maps).is_err());
        assert!(types::matches_type(&"encrypted".into(), &value, &maps));
        assert!(!types::matches_type(&"encrypted".into(), &"a".into(), &maps));
        let dumped = dump("encrypted", value.clone(), &maps).unwrap();
        assert_eq!(
            load("encrypted", dumped.clone(), &constraints(kw! {})),
            Ok(r#"{"count":1}"#.into())
        );
        assert_eq!(load("encrypted", dumped, &maps), Ok(value.clone()));
        let embedded = dump_embedded("encrypted", value.clone(), &maps).unwrap();
        assert_eq!(load_embedded("encrypted", embedded, &maps), Ok(value));

        let dates = inner("date", kw! {});
        let dumped = dump("encrypted", date("2026-12-03"), &dates).unwrap();
        assert_eq!(load("encrypted", dumped, &dates), Ok(date("2026-12-03")));
        let binaries = inner("binary", kw! {});
        let dumped = dump("encrypted", Value::binary([0, 255, 1]), &binaries).unwrap();
        assert_eq!(load("encrypted", dumped, &binaries), Ok(Value::binary([0, 255, 1])));
        let invalid = kw! { keys: v1(), inner_constraints: Value::from(kw! { foo: 1 }) };
        assert!(init_error("encrypted", invalid).starts_with("unknown options [:foo]"));
    }

    #[test]
    fn decryption_on_demand() {
        let on_demand = constraints(kw! { "decrypt?": false });
        let dumped = dump("encrypted", "secret", &on_demand).unwrap();
        let loaded = load("encrypted", dumped.clone(), &on_demand).unwrap();
        let Value::Encrypted(encrypted) = &loaded else { panic!() };
        assert_eq!(encrypted.decrypt(), Ok("secret".into()));
        assert_eq!(format!("{loaded:?}"), "#Ash.Encrypted<...>");
        for f in [cast, apply] {
            assert_eq!(f("encrypted", loaded.clone(), &on_demand), Ok(loaded.clone()));
        }
        assert!(types::matches_type(&"encrypted".into(), &loaded, &on_demand));
        assert_eq!(dump("encrypted", loaded.clone(), &on_demand), Ok(dumped));
        let embedded = dump_embedded("encrypted", loaded.clone(), &on_demand).unwrap();
        assert_eq!(load_embedded("encrypted", embedded, &on_demand), Ok(loaded.clone()));

        // Written with the first key again
        let rotated = constraints(kw! { keys: v2(), "decrypt?": false });
        let Value::Encrypted(encrypted) = loaded else { panic!() };
        let old = ash::value::Encrypted {
            ciphertext: encrypted.ciphertext.clone(),
            constraints: rotated.clone(),
        };
        let dumped = dump("encrypted", old, &rotated).unwrap();
        assert!(bytes(&dumped).starts_with(b"\x01\x02v2"));
        let new = load("encrypted", dumped.clone(), &rotated).unwrap();
        assert_eq!(dump("encrypted", new.clone(), &rotated), Ok(dumped));
        assert!(matches!(new, Value::Encrypted(new) if new.decrypt() == Ok("secret".into())));

        let dates = constraints(kw! { inner_type: atom!("date"), "decrypt?": false });
        let error = cast("encrypted", (*encrypted).clone(), &dates).unwrap_err();
        assert_eq!(
            error,
            "the value was encrypted with other keys, inner type, or inner constraints".into()
        );
    }

    #[test]
    fn other_formats_can_be_read() {
        let legacy = |prefix: &'static str| {
            read_compatibility("types_scalar.legacy", move |stored, _constraints| {
                let text = std::str::from_utf8(stored).ok()?.strip_prefix("legacy:")?;
                Some(format!("{prefix}{text}").into())
            })
        };
        let compatible = constraints(kw! { read_compatibility: legacy("") });
        let loaded = load("encrypted", "legacy:secret", &compatible);
        assert_eq!(loaded, Ok("secret".into()));
        assert_eq!(load("encrypted", "garbage", &compatible), Err(TypeError::Invalid));
        let dumped = dump("encrypted", loaded.unwrap(), &compatible).unwrap();
        assert_eq!(load("encrypted", dumped, &constraints(kw! {})), Ok("secret".into()));
        let with_prefix = constraints(kw! { read_compatibility: legacy("old-") });
        let loaded = load("encrypted", "legacy:secret", &with_prefix);
        assert_eq!(loaded, Ok("old-secret".into()));

        // Always written in the new format
        let on_demand = constraints(kw! { read_compatibility: legacy(""), "decrypt?": false });
        let loaded = load("encrypted", "legacy:secret", &on_demand).unwrap();
        let Value::Encrypted(encrypted) = &loaded else { panic!("{loaded:?} is decrypted") };
        assert_eq!(encrypted.decrypt(), Ok("secret".into()));
        let dumped = dump("encrypted", loaded, &on_demand).unwrap();
        assert_eq!(load("encrypted", dumped, &constraints(kw! {})), Ok("secret".into()));
        let strict = load("encrypted", "legacy:secret", &constraints(kw! {}));
        assert_eq!(strict, Err(TypeError::Invalid));
    }

    /// Has hooks for changes.
    struct Upcased;
    impl NewTypeOverrides for Upcased {
        fn handles_change(&self, _: &NewTypeBase<'_>) -> bool {
            true
        }
        fn handle_change(
            &self,
            _: &Value,
            new: Value,
            _: &Keyword,
            _: &NewTypeBase<'_>,
        ) -> TypeResult {
            Ok(new.to_string().to_uppercase().into())
        }
        fn prepare_change(
            &self,
            _: &Value,
            new: Value,
            _: &Keyword,
            _: &NewTypeBase<'_>,
        ) -> TypeResult {
            Ok(new.to_string().trim().into())
        }
    }

    #[test]
    fn changes_are_passed_on_to_the_inner_type() {
        let def = NewTypeDef::new("types_scalar.Upcased", || "string".into(), || kw! {});
        let inner = TypeRef::from_dynamic(def.into_type_with(Upcased));
        let constraints = constraints(kw! { inner_type: inner });
        let type_ = TypeRef::from("encrypted");
        let (old, new) = (Value::from("old"), Value::from(" new "));
        let prepared = types::prepare_change(&type_, &old, new, &constraints);
        assert_eq!(prepared, Ok("new".into()));
        let handled = types::handle_change(&type_, &old, "new".into(), &constraints);
        assert_eq!(handled, Ok("NEW".into()));
        // The old value is not known
        let dumped = dump("encrypted", "old", &constraints).unwrap();
        let on_demand = constraints.clone().with("decrypt?", false);
        let encrypted = load("encrypted", dumped, &on_demand).unwrap();
        let handled = types::handle_change(&type_, &encrypted, "new".into(), &on_demand);
        assert_eq!(handled, Ok("new".into()));
    }

    #[test]
    fn new_types_can_give_the_keys() {
        let constraints = || kw! { keys: v1(), inner_type: atom!("date") };
        let def = NewTypeDef::new("types_scalar.EncryptedDate", || "encrypted".into(), constraints);
        let type_ = TypeRef::from_dynamic(def.into_type());
        let init = |given: Keyword| types::init(&type_, given).unwrap();
        let decrypted = init(kw! {});
        let day = date("2026-12-03");
        assert_eq!(types::cast_input(&type_, "2026-12-03".into(), &decrypted), Ok(day.clone()));
        let dumped = types::dump_to_native(&type_, day.clone(), &decrypted).unwrap();
        assert_eq!(types::cast_stored(&type_, dumped.clone(), &decrypted), Ok(day.clone()));
        assert_eq!(types::storage_stability(&type_, &decrypted), StorageStability::Runtime);

        let on_demand = init(kw! { "decrypt?": false });
        let loaded = types::cast_stored(&type_, dumped, &on_demand).unwrap();
        assert_eq!(types::cast_input(&type_, loaded.clone(), &on_demand), Ok(loaded.clone()));
        let Value::Encrypted(loaded) = loaded else { panic!("the value is decrypted") };
        assert_eq!(loaded.decrypt(), Ok(day));
    }

    #[test]
    fn debug_output_does_not_contain_keys() {
        assert_eq!(
            format!("{:?}", EncryptionKey::aes_256("v1", [7; 32])),
            "#EncryptionKey<\"v1\", ...>"
        );
    }
}

mod hmac {
    use super::*;

    const SSN: &str = "123-45-6789";

    fn key() -> HmacKey {
        HmacKey::sha256(*b"a secret key with more than 32 bytes")
    }
    fn constraints(more: Keyword) -> Keyword {
        init("hmac", kw! { key: hmac_key("types_scalar.key", key) }.merge(&more))
    }
    fn hash(value: &str) -> Value {
        Value::binary(key().hash(value.as_bytes()))
    }

    #[test]
    fn hashes_of_ecto() {
        let hash = key().hash(b"what do ya want for nothing?");
        let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hex, "f35e7249c953134e397f8c91779015265ff94cfed3d787a2a1c2fc8c6b24fc02");
    }

    #[test]
    #[should_panic = "a key for Sha512 must have at least 64 bytes"]
    fn short_keys() {
        HmacKey::new(ash::types::builtin::HmacAlgorithm::Sha512, [0; 63]);
    }

    #[test]
    fn storage() {
        assert!(init_error("hmac", kw! {}).contains("required :key option not found"));
        let constraints = constraints(kw! {});
        assert_eq!(types::storage_type(&"hmac".into(), &constraints), StorageType::Binary);
        assert_eq!(dump("hmac", SSN, &constraints), Ok(hash(SSN)));
        let loaded = load("hmac", hash(SSN), &constraints).unwrap();
        assert!(
            matches!(&loaded, Value::Hmac(hmac) if Value::binary(hmac.hash.clone()) == hash(SSN))
        );
        assert_eq!(cast("hmac", loaded.clone(), &constraints), Ok(loaded.clone()));
        assert_eq!(dump("hmac", loaded.clone(), &constraints), Ok(hash(SSN)));
        let embedded = dump_embedded("hmac", SSN, &constraints).unwrap();
        assert_eq!(load_embedded("binary", embedded.clone(), &kw! {}), Ok(hash(SSN)));
        assert_eq!(load_embedded("hmac", embedded.clone(), &constraints), Ok(loaded.clone()));
        assert_eq!(dump_embedded("hmac", loaded.clone(), &constraints), Ok(embedded));
        for f in [cast, dump, load, dump_embedded, load_embedded] {
            assert_eq!(f("hmac", Value::Nil, &constraints), Ok(Value::Nil));
        }
        let text = format!("{loaded:?}");
        assert!(text.contains("hash:") && !text.contains("types_scalar"), "{text}");
    }

    #[test]
    fn comparison() {
        let strings = constraints(kw! {});
        let dates = constraints(kw! { inner_type: atom!("date") });
        let loaded = load("hmac", hash(SSN), &strings).unwrap();
        let other = load("hmac", hash(SSN), &dates).unwrap();
        let equal =
            |left: &Value, right: &Value| types::equal(&"hmac".into(), left, right, &strings);
        assert!(equal(&loaded, &other));
        assert!(equal(&loaded, &SSN.into()) && equal(&SSN.into(), &loaded));
        assert!(!equal(&loaded, &"999".into()) && !equal(&loaded, &Value::Nil));
        assert!(comparable::equal(&loaded, &load("hmac", hash(SSN), &strings).unwrap()));
        assert!(comparable::equal(&loaded, &SSN.into()));
        assert!(comparable::equal(&SSN.into(), &loaded));
        assert!(!comparable::equal(&loaded, &"999".into()));
        let error = comparable::try_compare(&loaded, &other).unwrap_err();
        assert!(error.message_text().contains("cannot compare hashes"));
        assert_eq!(
            cast("hmac", loaded, &dates),
            Err("the hash was calculated with another key, inner type, or inner constraints".into())
        );
    }

    #[test]
    fn inner_types() {
        let integers = constraints(kw! { inner_type: atom!("integer") });
        assert_eq!(cast("hmac", "42", &integers), Ok(42.into()));
        assert!(cast("hmac", "a", &integers).is_err());
        assert_eq!(dump("hmac", 42, &integers), Ok(hash("42")));
        let loaded = load("hmac", hash("42"), &integers).unwrap();
        assert_eq!(comparable::compare(&loaded, &42.into()), Ordering::Equal);
        assert_eq!(comparable::compare(&loaded, &"42".into()), Ordering::Equal);
        assert!(types::matches_type(&"hmac".into(), &loaded, &integers));
        assert!(types::matches_type(&"hmac".into(), &42.into(), &integers));
    }
}
