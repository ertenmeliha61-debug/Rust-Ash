//! Fields whose stored form can not be compared, such as encrypted ones: the data layer can only check
//! them for `nil`, and everything else happens in memory.

use crate::support::{assert_error, id};
use ash::filter::unstable::unstable_storage_refs_in;
use ash::manifest::Visibility;
use ash::manifest::generator::{build_capabilities, build_resource};
use ash::prelude::*;
use ash::resource::{AggregateKind, BulkStrategy, CustomAggregate};
use ash::sort::SortOrder;
use ash::types::{self, ConstraintKind, ConstraintSpec, StorageStability, StorageType, TypeResult};
use ash::{BulkResult, BulkStatus};
use std::any::Any;

/// Text that is not stored in the same way every time, unless the constraints say so.
pub struct Scrambled;
impl types::AsType for Scrambled {
    fn type_ref() -> TypeRef {
        TypeRef::new(&Scrambled)
    }
}
impl Type for Scrambled {
    fn name(&self) -> Atom {
        atom!("StorageStability.Scrambled")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let values = ["stable", "runtime", "opaque"].map(Value::atom).to_vec();
        vec![ConstraintSpec::new("stability", ConstraintKind::OneOf(values), "")]
    }
    fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        match constraints.get_atom("stability").as_ref().map(Atom::as_str) {
            Some("stable") => StorageStability::Stable,
            Some("opaque") => StorageStability::Opaque,
            _ => StorageStability::Runtime,
        }
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::Str(_) => Ok(value),
            _ => Err("is invalid".into()),
        }
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}

domain! {
    StabilityDomain;
    resources { allow_unregistered? true }
}
resource! {
    pub Profile, domain: StabilityDomain, embedded: true, name: "StorageStability.Profile";
    attributes {
        attribute :name, :string, public?: true
        attribute :secret, Scrambled, public?: true
    }
}
resource! {
    pub Thing, domain: StabilityDomain, data_layer: Ets, name: "StorageStability.Thing";
    ets { private? true }
    actions {
        defaults [:read, create: :*, update: :*]
        update :suffix_name {
            require_atomic? false
            change atomic_update(:name, expr(secret <> "-x"))
        }
        update :suffix_name_atomically { change atomic_update(:name, expr(secret <> "-x")) }
        update :require_secret {
            accept [:name]
            validate attribute_equals(:secret, "a")
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :secret, Scrambled, public?: true
        attribute :hidden, Scrambled, constraints: [stability: :opaque], public?: true
        attribute :plain, Scrambled, constraints: [stability: :stable], public?: true
        attribute :holder_id, :uuid, public?: true
        attribute :profile, Profile, public?: true
        attribute :details, :map, constraints: [fields: [secret: [type: Scrambled]]], public?: true
    }
    calculations {
        calculate :secret_copy, :string, expr(secret), public?: true
        calculate :profile_secret, :string, expr(profile[:secret]), public?: true
        calculate :lower_name_and_secret, :string, expr(fragment("lower(?)", name) <> secret)
        calculate :secret_taken?, :boolean, expr(exists(Thing, secret == "a")), public?: true
        calculate :hidden_copy, :string, expr(hidden), public?: true
        calculate :hidden_present?, :boolean, expr(not is_nil(hidden)), public?: true
        calculate :name_shouted, :string, expr(name <> "!")
        calculate :name_shouted_twice, :string, expr(name_shouted <> name_shouted)
    }
}
resource! {
    pub Holder, domain: StabilityDomain, data_layer: Ets, name: "StorageStability.Holder";
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships { has_many :things, Thing, public?: true }
    aggregates {
        count :secret_count, :things, field: :secret, public?: true
        first :first_secret, :things, :secret, public?: true
        list :secrets, :things, :secret
        exists :has_secret, :things, filter: expr(not is_nil(secret))
        max :max_secret, :things, :secret
        count :unique_secret_count, :things, field: :secret, uniq?: true
        list :secret_copies, :things, :secret_copy
    }
    calculations {
        calculate :first_secret_shouted, :string, expr(first_secret <> "!")
        calculate :secret_count_plus_one, :integer, expr(secret_count + 1)
    }
}

fn thing(input: Map) -> Record {
    ash::create_input(Thing, input, ()).unwrap()
}
fn filter(filter: Expr) -> ash::Result<Vec<Record>> {
    ash::read(Query::new(Thing::resource()).filter(filter), ())
        .map(|results| results.into_iter().collect())
}
const ONLY_NIL_CHECKS: &str = "secret cannot be referenced in filters, except in is_nil checks";

#[test]
fn fields_that_only_use_stable_storage() {
    let stable = |resource: Resource, name: &str| resource.is_stable_storage_field(name);
    for name in ["name", "plain", "name_shouted", "name_shouted_twice"] {
        assert!(stable(Thing::resource(), name), "{name}");
    }
    for name in ["secret", "profile", "details", "secret_copy", "profile_secret", "hidden_present?"]
    {
        assert!(!stable(Thing::resource(), name), "{name}");
    }
    for name in ["secret_count", "secret_count_plus_one"] {
        assert!(stable(Holder::resource(), name), "{name}");
    }
    for name in ["first_secret", "first_secret_shouted"] {
        assert!(!stable(Holder::resource(), name), "{name}");
    }
    // Even when the rest of the expression makes no sense
    let refs = |expr: Expr| unstable_storage_refs_in(&expr, Thing::resource()).len();
    assert_eq!(refs(expr!(secret == does_not_exist)), 1);
    assert_eq!(refs(expr!(name == does_not_exist)), 0);
}

#[test]
fn unstable_fields_can_not_be_sorted_on() {
    let sortable = |name: &str| Thing::resource().sortable(name, false);
    for name in ["secret", "hidden", "profile", "details"] {
        assert!(!sortable(name), "{name}");
    }
    assert!(sortable("plain") && sortable("name"));
    let query = || Query::new(Thing::resource());
    for query in [
        query().sort("secret"),
        query().distinct("name").distinct_sort("secret"),
        query().sort((expr!(type(profile[:secret], :string)), SortOrder::Asc)),
    ] {
        let error = ash::read(query, ()).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Invalid, "{error}");
    }
    assert!(ash::read(query().distinct("name").distinct_sort("name"), ()).unwrap().is_empty());
}

mod filters {
    use super::*;

    #[test]
    fn can_check_for_nil() {
        thing(map! { secret: "a", hidden: "b" });
        thing(map! {});
        let secrets = |expr: Expr| -> Vec<Value> {
            filter(expr).unwrap().iter().map(|record| record["secret"].clone()).collect()
        };
        assert_eq!(secrets(expr!(not is_nil(secret))), ["a".into()]);
        assert_eq!(secrets(expr!(is_nil(secret))), [Value::Nil]);
        assert_eq!(secrets(expr!(not is_nil(hidden))), ["a".into()]);
        assert_eq!(secrets(expr!(is_nil(profile))).len(), 2);
        assert!(secrets(expr!(plain == "x")).is_empty());
    }

    #[test]
    fn can_not_do_anything_else() {
        thing(map! { secret: "a", hidden: "b" });
        for expr in [
            expr!(secret == "a"),
            expr!(is_nil(secret) or secret == "a"),
            // Through calculations, other resources and containers
            expr!(secret_copy == "a"),
            expr!(secret_taken?),
            expr!(exists(Holder, parent(secret) == "a")),
            expr!(exists(Thing, secret == "a")),
        ] {
            assert_error(filter(expr), ONLY_NIL_CHECKS);
        }
        let profile = map! { name: "n" };
        for expr in [
            expr!(hidden == "b"),
            expr!(profile[:secret] == "a"),
            expr!(details[:secret] == "a"),
            expr!(profile == ^profile),
        ] {
            assert_error(filter(expr), "except in is_nil checks");
        }
    }

    #[test]
    fn stable_values_in_unstable_containers() {
        thing(map! { profile: map! { name: "n", secret: "p" } });
        thing(map! {});
        assert_eq!(filter(expr!(profile[:name] == "n")).unwrap().len(), 1);
        assert_eq!(filter(expr!(not is_nil(profile[:secret]))).unwrap().len(), 1);
        let query = Query::new(Thing::resource())
            .sort((expr!(type(profile[:name], :string)), SortOrder::Asc));
        assert_eq!(ash::read(query, ()).unwrap().len(), 2);
    }
}

mod calculations {
    use super::*;

    fn load(name: &str) -> ash::Result<Record> {
        let record = thing(map! {
            name: "N", secret: "a", hidden: "b", profile: map! { name: "n", secret: "p" },
        });
        ash::load(record, name, ())
    }

    #[test]
    fn run_on_loaded_values() {
        assert_eq!(load("secret_copy").unwrap()["secret_copy"], "a".into());
        assert_eq!(load("profile_secret").unwrap()["profile_secret"], "p".into());
        assert_eq!(load("hidden_present?").unwrap()["hidden_present?"], true.into());
        let query = Query::new(Thing::resource()).load("secret_copy");
        let read = ash::read(query, ()).unwrap();
        assert!(read.into_iter().all(|record| record["secret_copy"] == "a".into()));
    }

    #[test]
    fn that_need_the_data_layer_fail() {
        assert_error(load("lower_name_and_secret"), "cannot be calculated in Elixir");
        assert_error(load("hidden_copy"), "hidden cannot be referenced");
    }

    #[test]
    fn values_are_never_sent_to_the_data_layer() {
        let calculate = |opts: Opts| {
            ash::calculate(Thing::resource(), "secret_copy", opts.refs(map! { secret: "a" }))
        };
        assert_eq!(calculate(opts! {}).unwrap(), "a".into());
        assert_error(
            calculate(opts! { use_data_layer: true }),
            "the data layer cannot receive the value of :secret",
        );
    }

    /// Calculations of a query are checked by their own expression, not by the one of the resource
    /// with the same name.
    #[test]
    fn names_do_not_matter() {
        let calculated = |name: &str, expr: Expr| {
            thing(map! { name: "a", secret: "b" });
            let query = Query::new(Thing::resource()).calculate(name, "string", expr, ());
            let calculation = query.calculations.values().next().unwrap().clone();
            ash::read(query.sort((calculation, SortOrder::Asc)), ())
        };
        assert!(calculated("name_shouted", expr!(name <> "?")).is_ok());
        for name in ["name_shouted", "not_a_calculation"] {
            let error = assert_error(calculated(name, expr!(secret)), "storage is unstable");
            assert!(error.to_string().contains("secret"), "{error}");
        }
    }
}

mod aggregates {
    use super::*;

    fn holder() -> Record {
        let holder = ash::create_input(Holder, map! {}, ()).unwrap();
        thing(map! { secret: "a", holder_id: id(&holder) });
        holder
    }

    #[test]
    fn values_can_be_counted_and_returned() {
        let names = ["secret_count", "first_secret", "secrets", "has_secret"];
        let loaded = ash::load(holder(), names, ()).unwrap();
        assert_eq!(loaded["secret_count"], 1.into());
        assert_eq!(loaded["first_secret"], "a".into());
        assert_eq!(loaded["secrets"], list!["a"]);
        assert_eq!(loaded["has_secret"], true.into());
        let loaded = ash::load(holder(), "first_secret_shouted", ()).unwrap();
        assert_eq!(loaded["first_secret_shouted"], "a!".into());
    }

    #[test]
    fn values_can_not_be_compared() {
        for name in ["max_secret", "unique_secret_count"] {
            assert_error(ash::load(holder(), name, ()), "because its storage is not stable");
        }
        assert_error(
            ash::load(holder(), "secret_copies", ()),
            "references secret, whose storage is unstable",
        );
    }

    #[test]
    fn results_are_as_unstable_as_the_field() {
        holder();
        let read = |query: Query| ash::read(query, ()).map(|results| results.len());
        let query = || Query::new(Holder::resource());
        assert_eq!(read(query().filter(expr!(not is_nil(first_secret)))).unwrap(), 1);
        let filtered = read(query().filter(expr!(first_secret == "a")));
        assert_error(filtered, "except in is_nil checks");
        assert!(read(query().sort("first_secret")).is_err());
    }

    struct Counting;
    impl CustomAggregate for Counting {
        fn describe(&self) -> String {
            "Counting".into()
        }
        fn min_storage_stability(&self) -> StorageStability {
            StorageStability::Runtime
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    #[test]
    fn the_least_stable_storage_that_is_supported() {
        let least = |kind: AggregateKind, uniq| kind.min_storage_stability(uniq, None);
        assert_eq!(least(AggregateKind::List, false), StorageStability::Opaque);
        assert_eq!(least(AggregateKind::List, true), StorageStability::Stable);
        assert_eq!(least(AggregateKind::Max, false), StorageStability::Stable);
        let custom = AggregateKind::Custom("string".into());
        let stability = custom.min_storage_stability(false, Some(&Counting));
        assert_eq!(stability, StorageStability::Runtime);
    }
}

mod writes {
    use super::*;

    #[test]
    fn expressions_are_evaluated_on_the_loaded_record() {
        let record = thing(map! { name: "n", secret: "a" });
        let changeset = Changeset::for_update(&record, "update", map! {}, ())
            .atomic_update("secret", expr!(name));
        assert!(changeset.atomics.is_empty());
        assert_eq!(changeset.get_attribute("secret"), "n".into());
        assert_eq!(ash::update(changeset, ()).unwrap()["secret"], "n".into());

        let record = thing(map! { name: "n", secret: "a" });
        let changeset = Changeset::for_update(&record, "suffix_name", map! {}, ());
        assert!(changeset.atomics.is_empty());
        assert_eq!(ash::update(changeset, ()).unwrap()["name"], "a-x".into());
    }

    #[test]
    fn actions_that_must_be_atomic_fail() {
        let record = thing(map! { name: "n", secret: "a" });
        let changeset = Changeset::for_update(&record, "suffix_name_atomically", map! {}, ());
        let error = assert_error(ash::update(changeset, ()), "because its storage is unstable");
        assert_eq!(error.class(), ErrorClass::Framework);
    }

    #[test]
    fn bulk_updates_stream_instead() {
        for (action, input, expected) in
            [("suffix_name", map! {}, "a-x"), ("require_secret", map! { name: "m" }, "m")]
        {
            crate::support::clear(Thing::resource());
            thing(map! { name: "n", secret: "a" });
            let update = |strategies: &[BulkStrategy]| -> BulkResult {
                let opts =
                    opts! { strategy: strategies, return_records: true, return_errors: true };
                ash::bulk_update(Thing::resource(), action, input.clone(), opts)
            };
            let result = update(&[BulkStrategy::Atomic]);
            assert_eq!(result.status, BulkStatus::Error, "{action}");
            let error = result.errors.unwrap()[0].to_string();
            assert!(error.contains("because its storage is unstable"), "{error}");
            let result = update(&[BulkStrategy::Atomic, BulkStrategy::Stream]);
            assert_eq!(result.status, BulkStatus::Success, "{action}: {:?}", result.errors);
            assert_eq!(result.records.unwrap()[0]["name"], expected.into());
        }
    }

    #[test]
    fn upserts_can_not_use_the_incoming_value() {
        let input = map! { name: "x", secret: "a" };
        let changeset =
            Changeset::for_create(Thing::resource(), "create", input, opts! { upsert: true })
                .atomic_update("name", expr!(upsert_conflict(:secret)));
        assert!(!changeset.valid);
        let error = ash::error::to_error_class(changeset.errors).to_string();
        assert!(error.contains("because its storage is unstable"), "{error}");
    }
}

#[test]
fn the_manifest_offers_only_nil_checks() {
    let (capabilities, _) = build_capabilities(&[]);
    let build =
        |resource: Resource| build_resource(resource, Visibility::default(), Some(&capabilities));
    let operators = |field: &ash::manifest::Field| -> Vec<Atom> {
        field.filter_operators.iter().flatten().map(|applicable| applicable.name).collect()
    };
    let thing = build(Thing::resource());
    let secret = thing.field("secret").unwrap();
    assert!(secret.filterable && !secret.sortable);
    assert_eq!(operators(secret), [atom!("is_nil")]);
    assert!(secret.filter_functions.as_ref().is_none_or(Vec::is_empty));
    assert!(operators(thing.field("plain").unwrap()).contains(&atom!("==")));

    let holder = build(Holder::resource());
    let first_secret = holder.field("first_secret").unwrap();
    assert!(!first_secret.sortable);
    assert_eq!(operators(first_secret), [atom!("is_nil")]);
    assert!(holder.field("secret_count").unwrap().sortable);
}

mod definitions {
    use super::*;

    resource! {
        UnstableIdentity, domain: StabilityDomain, data_layer: Ets;
        attributes {
            uuid_primary_key :id
            attribute :secret, Scrambled, public?: true
        }
        identities { identity :unique_secret, [:secret] }
    }
    resource! {
        UnstablePrimaryKey, domain: StabilityDomain, data_layer: Ets;
        attributes { attribute :id, Scrambled, primary_key?: true, allow_nil?: false }
    }
    resource! {
        UnstableRelationship, domain: StabilityDomain, data_layer: Ets;
        attributes {
            uuid_primary_key :id
            attribute :secret, Scrambled, public?: true
        }
        relationships {
            has_many :things, Thing, source_attribute: :secret, destination_attribute: :name
        }
    }
    resource! {
        UnstableTenant, domain: StabilityDomain, data_layer: Ets;
        multitenancy { strategy :attribute  attribute :tenant }
        attributes {
            uuid_primary_key :id
            attribute :tenant, Scrambled, public?: true
        }
    }

    #[test]
    fn that_need_stable_storage_are_reported() {
        for (resource, expected) in [
            (
                UnstableIdentity::resource(),
                "Identity keys must have stable storage, but :secret does not",
            ),
            (
                UnstablePrimaryKey::resource(),
                "Primary keys must have stable storage, but :id does not",
            ),
            (UnstableRelationship::resource(), "secret, whose storage is unstable"),
            (
                UnstableTenant::resource(),
                "Attribute tenant used in multitenancy configuration has unstable storage",
            ),
        ] {
            let verification = resource.verification();
            let mut problems = verification.warnings.clone();
            problems.extend(resource.verify().err().map(|error| error.to_string()));
            assert!(problems.iter().any(|p| p.contains(expected)), "{expected}: {problems:?}");
        }
    }
}
