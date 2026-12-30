//! Tests of filters on fields whose type stands in for another one, and in resources with tenants.

use ash::expr::function::{FunctionArgs, build, builtin};
use ash::expr::{Function, Ref, RefField};
use ash::prelude::*;
use ash::types::{CompositeField, StorageType, TypeResult};
use ash::value::Range;

domain! {
    pub FilterTypes;
    resources { allow_unregistered? true }
}

/// How often something was liked and shared: a composite type that is stored as a map.
struct Engagement;
impl Type for Engagement {
    fn name(&self) -> Atom {
        atom!("FilterTypes.Engagement")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn composite(&self, _: &Keyword) -> bool {
        true
    }
    fn composite_types(&self, _: &Keyword) -> Vec<CompositeField> {
        ["likes", "shares"]
            .map(|name| CompositeField {
                name: Atom::new(name),
                storage_key: None,
                type_: "integer".into(),
                constraints: kw! {},
            })
            .into()
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        let is_count = |name: &str| value.field(name).as_int().is_some();
        match value.is_nil() || (is_count("likes") && is_count("shares")) {
            true => Ok(value),
            false => Err("is invalid".into()),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}
static ENGAGEMENT: Engagement = Engagement;

/// A composite type that says itself which type it stands in for.
struct EngagementTuple;
impl Type for EngagementTuple {
    fn name(&self) -> Atom {
        atom!("FilterTypes.EngagementTuple")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn composite(&self, _: &Keyword) -> bool {
        true
    }
    fn acts_as(&self, _: &Keyword) -> Option<TypeRef> {
        Some("tuple".into())
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}

resource! {
    pub Post, domain: FilterTypes, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :category, :ci_string, public?: true
        attribute :engagement, TypeRef::new(&ENGAGEMENT), public?: true
        attribute :engagements, TypeRef::array(TypeRef::new(&ENGAGEMENT)), public?: true
        attribute :score, :integer, public?: true
        attribute :valid_at, :range, public?: true, constraints: [inner_type: :integer]
        create_timestamp :inserted_at
    }
    calculations {
        calculate :likes, :integer, expr(type(get_path(engagement, [:likes]), :integer))
    }
}

fn seed() -> Record {
    let input = map! {
        title: "hello",
        engagement: map! { likes: 1, shares: 2 },
        score: 3,
        valid_at: Range::new(1, 10),
    };
    ash::create_input(Post, input, ()).unwrap()
}
fn posts() -> Query {
    Query::new(Post::resource())
}
fn count(query: Query) -> usize {
    ash::read(query, ()).unwrap().len()
}

#[test]
fn composite_values() {
    let post = seed();
    let input = |shares: i64| {
        let shares = map! { ("at_path"): ["shares"], ("eq"): shares };
        posts().filter_input(map! { ("engagement"): shares })
    };
    assert_eq!((count(input(2)), count(input(3))), (1, 0));
    assert_eq!(ash::load(post, "likes", ()).unwrap()["likes"], 1.into());
    assert_eq!(count(posts().filter(expr!(likes == 1))), 1);
    assert_eq!(count(posts().filter(expr!(likes == 2))), 0);
    assert_eq!(count(posts().filter(expr!(engagement[:likes] < engagement[:shares]))), 1);

    let engagement = TypeRef::new(&ENGAGEMENT);
    let acts_as = |type_: &TypeRef| ash::types::acts_as(type_, &kw! {});
    assert_eq!(acts_as(&engagement), Some("map".into()));
    assert_eq!(acts_as(&TypeRef::array(engagement)), Some(TypeRef::array("map")));
    assert_eq!(acts_as(&TypeRef::new(&EngagementTuple)), Some("tuple".into()));
}

#[test]
fn ranges_within_ranges() {
    seed();
    let input = |range: Range| {
        posts().filter_input(map! { ("valid_at"): map! { ("range_contains"): range } })
    };
    assert_eq!(count(input(Range::new(2, 3))), 1);
    assert_eq!(count(input(Range::new(2, 30))), 0);
}

#[test]
fn errors_of_queries() {
    for input in [
        map! { ("score"): map! { ("contains"): "x" } },
        map! { ("title"): map! { ("range_contains"): "x" } },
        map! { ("title"): map! { ("contains"): map! { ("a"): 1 } } },
        map! { ("or"): list![] },
    ] {
        let query = posts().filter_input(input);
        let kinds: Vec<ErrorKind> = query.errors.iter().map(|error| error.kind()).collect();
        assert_eq!(kinds, [ErrorKind::InvalidFilterValue]);
        assert_eq!(ash::read(query, ()).unwrap_err().class(), ErrorClass::Invalid);
    }
}

/// Functions of data layers often only declare the most general type.
mod narrow_functions {
    use super::*;
    use ash::signatures;

    struct Shout;
    impl Function for Shout {
        signatures! { ["string", "string"] => "boolean" }
        fn name(&self) -> Atom {
            atom!("filter_types_shout")
        }
        fn predicate(&self) -> bool {
            true
        }
    }
    struct AgeAt;
    impl Function for AgeAt {
        signatures! { ["utc_datetime"] => "integer" }
        fn name(&self) -> Atom {
            atom!("filter_types_age_at")
        }
    }
    fn field(name: &str) -> Expr {
        let attribute = Post::resource().attribute(Atom::new(name)).unwrap().clone();
        Expr::reference(Ref {
            resource: Some(Post::resource()),
            ..Ref::new(RefField::Attribute(attribute), vec![])
        })
    }

    #[test]
    fn take_types_that_act_as_theirs() {
        assert!(matches!(Shout.args(), FunctionArgs::Overloads(_)));
        let is_call = |built: Result<Expr>| matches!(built, Ok(Expr::Function(_)));
        assert!(is_call(build(&Shout, vec![field("category"), "x".into()])));
        assert!(is_call(build(&AgeAt, vec![field("inserted_at")])));
        let path = Expr::from([atom!("likes")]);
        assert!(is_call(build(builtin("get_path").unwrap(), vec![field("engagement"), path])));
        let error = build(&Shout, vec![field("score"), "x".into()]).unwrap_err();
        assert!(error.message_text().contains("filter_types_shout"), "{error}");
    }
}

mod tenants {
    use super::*;

    resource! {
        pub Organization, domain: FilterTypes, data_layer: Ets;
        ets { private? true }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        }
        calculations { calculate :tenant, :string, expr("tenant_" <> type(id, :string)) }
        actions { default_accept :*  defaults [:read, create: :*] }
    }
    resource! {
        pub Member, domain: FilterTypes, data_layer: Ets;
        ets { private? true }
        multitenancy { strategy :context }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        }
        actions { default_accept :*  defaults [:read, :create] }
        relationships {
            has_one :organization, Organization {
                public? true
                no_attributes? true
                filter expr(tenant == ^tenant())
            }
        }
    }
    resource! {
        pub Owned, domain: FilterTypes, data_layer: Ets;
        ets { private? true }
        multitenancy { strategy :attribute  attribute :owner }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :owner, :integer, primary_key?: true, allow_nil?: false, public?: true
        }
        actions {
            default_accept :*
            defaults [:read, update: :*]
            create :create {
                primary? true
                argument :parts, {:array, :map}
                change manage_relationship(:parts, type: :direct_control)
            }
            destroy :destroy {
                primary? true
                change cascade_destroy(:parts)
            }
        }
        relationships { has_many :parts, OwnedPart }
    }
    resource! {
        pub OwnedPart, domain: FilterTypes, data_layer: Ets;
        ets { private? true }
        multitenancy { strategy :attribute  attribute :owner }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :owner, :integer, allow_nil?: false, public?: true
        }
        actions { default_accept :*  defaults [:read, :create, :update, :destroy] }
        relationships { belongs_to :owned, Owned, public?: true, attribute_type: :integer }
    }
    resource! {
        pub TwoKeys, domain: FilterTypes, data_layer: Ets;
        ets { private? true }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :owner, :integer, primary_key?: true, allow_nil?: false, public?: true
        }
        actions { default_accept :*  defaults [:read, :create] }
    }
    fn tenant() -> Opts {
        opts! { tenant: 1 }
    }

    #[test]
    fn in_filters_of_relationships() {
        ash::tenant::register_converter(Organization::resource(), |organization, _| {
            let organization = ash::load(organization.clone(), "tenant", ()).unwrap();
            organization.value("tenant")
        });
        for id in [1000, 1001] {
            ash::create_input(Organization, map! { id: id }, ()).unwrap();
        }
        let organization = ash::get(Organization, 1000, ()).unwrap();
        for tenant in [Value::from("tenant_1000"), organization.into()] {
            let member = |opts: Opts| {
                let opts = opts.tenant(tenant.clone()).load("organization");
                ash::read_one(Query::new(Member::resource()), opts).unwrap()
            };
            if member(opts! {}).is_none() {
                let opts = opts! { tenant: tenant.clone() };
                ash::create_input(Member, map! { id: 1 }, opts).unwrap();
            }
            let member = member(opts! {}).unwrap();
            assert_eq!(member.related("organization").unwrap()["id"], 1000.into());
        }
    }
    #[test]
    fn are_no_part_of_the_key() {
        ash::create_input(Owned, map! { id: 1000, owner: 1 }, tenant()).unwrap();
        assert_eq!(ash::get(Owned, 1000, tenant()).unwrap()["id"], 1000.into());
        ash::create_input(TwoKeys, map! { id: 1000, owner: 1 }, ()).unwrap();
        assert_eq!(ash::get(TwoKeys, 1000, ()).unwrap_err().class(), ErrorClass::Invalid);
        assert!(ash::get(TwoKeys, map! { id: 1000, owner: 1 }, ()).is_ok());
    }
    #[test]
    fn apply_to_related_records() {
        let parts: Value = [1, 2, 3].map(|id| map! { id: id, owner: 1 }).into_iter().collect();
        let input = map! { id: 1000, owner: 1, parts: parts };
        ash::create_input(Owned, input, tenant()).unwrap();
        assert_eq!(ash::read(OwnedPart, tenant()).unwrap().len(), 3);
        let owned = ash::get(Owned, 1000, tenant()).unwrap();
        ash::destroy(Changeset::for_destroy(&owned, "destroy", (), tenant()), ()).unwrap();
        assert_eq!(ash::read(OwnedPart, tenant()).unwrap().len(), 0);
    }
    #[test]
    fn updates_without_changes_keep_what_is_loaded() {
        let opts = tenant().load("parts");
        let owned = ash::create_input(Owned, map! { id: 1000, owner: 1 }, opts).unwrap();
        assert_eq!(owned["parts"], list![]);
        let owned = ash::update_input(&owned, map! {}, tenant()).unwrap();
        assert_eq!(owned["parts"], list![]);
    }
}
