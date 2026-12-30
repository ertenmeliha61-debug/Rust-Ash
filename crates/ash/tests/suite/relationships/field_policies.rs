//! Policies and preparations that apply to related records.

use super::*;
use crate::support::id;
use ash::page::{Page, PageOpts};

domain! { pub RelPolicyDomain; resources { allow_unregistered? true } }
resource! {
    pub RelSettings, embedded: true, authorizers: [PolicyAuthorizer];
    attributes {
        attribute :language, :string, public?: true
        attribute :secret, :string, public?: true
        attribute :secret_visible?, :boolean, public?: true, default: false
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :secret { authorize_if expr(secret_visible?) }
        field_policy :* { authorize_if always() }
    }
}
ash::new_type! { pub RelWrappedSettings, subtype_of: RelSettings }
resource! {
    pub RelDoc, domain: RelPolicyDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :position, :integer, public?: true
        attribute :parent_id, :uuid, public?: true
        attribute :secret, :string, public?: true
        attribute :settings, RelSettings, public?: true
        attribute :wrapped_settings, RelWrappedSettings, public?: true
    }
    calculations {
        calculate :default_settings, {:array, RelSettings}, |docs, _| {
            let settings = Record::build(RelSettings::resource(), map! { language: "en" });
            Ok(vec![list![settings]; docs.len()])
        }, public?: true
    }
    relationships {
        belongs_to :parent, RelDoc, define_attribute?: false, public?: true
        has_many :children, RelDoc, destination_attribute: :parent_id, public?: true
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :secret { forbid_if always() }
        field_policy :* { authorize_if always() }
    }
}
fn doc(input: Map) -> Record {
    create(RelDoc::resource(), input)
}
fn settings(language: &str) -> Map {
    map! { language: language, secret: "a" }
}

#[test]
fn of_embedded_attributes() {
    doc(map! { position: 1, settings: settings("en") });
    doc(map! { position: 2, settings: () });
    let visible = settings("pl").merge(map! { "secret_visible?": true });
    doc(map! { position: 3, settings: visible });
    doc(map! { position: 4, wrapped_settings: settings("de") });
    let query = RelDoc::query().sort("position").load("default_settings");
    let docs = ash::read(query, opts! { authorize: true }).unwrap();
    assert_eq!(docs[0]["settings"].field("language"), "en".into());
    assert!(docs[0]["settings"].field("secret").is_forbidden_field());
    assert!(docs[1]["settings"].is_nil());
    assert_eq!(docs[2]["settings"].field("secret"), "a".into());
    assert_eq!(docs[3]["wrapped_settings"].field("language"), "de".into());
    assert!(docs[3]["wrapped_settings"].field("secret").is_forbidden_field());
    let calculated = docs[0]["default_settings"].as_list().unwrap();
    assert_eq!(calculated[0].field("language"), "en".into());
}

#[test]
fn of_related_records() {
    let parent = doc(map! { secret: "s", settings: settings("en") });
    for position in 1..=2 {
        let input = map! {
            position: position, parent_id: id(&parent), secret: "s", settings: settings("pl"),
        };
        doc(input);
    }
    let load =
        |load: LoadStatement| ash::load(parent.clone(), load, opts! { authorize: true }).unwrap();
    let children = load(("children", "parent").into()).related_list("children");
    assert_eq!(children.len(), 2);
    let paged = load(("children", RelDoc::query().page(PageOpts::new().limit(1))).into());
    let Value::Opaque(page) = &paged["children"] else { panic!("expected a page") };
    let page = page.downcast_ref::<Page>().unwrap();
    assert_eq!(page.len(), 1);

    let parents = children.iter().filter_map(|child| child.related("parent"));
    for related in children.iter().chain(parents).chain(page.iter()) {
        assert!(related["secret"].is_forbidden_field());
        assert!(related["settings"].field("secret").is_forbidden_field());
    }
}

/// What is hidden stays hidden when more is loaded on the records, also when they were read without
/// authorization before.
#[test]
fn of_records_that_are_loaded_already() {
    let parent = doc(map! { secret: "s", settings: settings("en") });
    doc(map! { parent_id: id(&parent), secret: "s", settings: settings("pl") });
    let authorized = || opts! { authorize: true };
    let hidden = |record: &Record| {
        record["secret"].is_forbidden_field()
            && record["settings"].field("secret").is_forbidden_field()
    };
    let loaded = ash::load(parent.clone(), "children", authorized()).unwrap();
    let trusted = ash::load(parent, "children", opts! { authorize: false }).unwrap();
    assert!(!hidden(&trusted.related_list("children")[0]));
    for (parent, was_hidden) in [(loaded, true), (trusted, false)] {
        let parent = ash::load(parent, ("children", "parent"), authorized().lazy(true)).unwrap();
        let child = parent.related_list("children").remove(0);
        // What the caller has already is not taken away.
        assert_eq!(hidden(&child), was_hidden);
        assert!(hidden(child.related("parent").unwrap()));
        // Reading it again as the actor hides it.
        let parent = ash::load(parent, ("children", "parent"), authorized()).unwrap();
        let child = parent.related_list("children").remove(0);
        assert!(hidden(&child) && hidden(child.related("parent").unwrap()));
    }
}

/// Hiding fields is work for each record that is read, not for each level that it is loaded on.
mod once_for_each_level {
    use super::*;
    use crate::support::{see, seen};
    use ash::Keyword;
    use ash::types::{AsType, Rewrite, StorageType, TypeLoadContext, TypeResult};

    /// Notes when fields are hidden inside of its values.
    struct Noted;
    impl Type for Noted {
        fn name(&self) -> Atom {
            atom!("Relationships.Noted")
        }
        fn storage_type(&self, _: &Keyword) -> StorageType {
            StorageType::String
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
        fn can_load(&self, _: &Keyword) -> bool {
            true
        }
        fn load(
            &self,
            values: Vec<Value>,
            _: &LoadStatement,
            _: &Keyword,
            _: &TypeLoadContext,
        ) -> Result<Vec<Value>> {
            Ok(values)
        }
        fn rewrite(&self, value: Value, rewrites: &[Rewrite], _: &Keyword) -> Value {
            if rewrites.iter().any(|rewrite| matches!(rewrite, Rewrite::CleanupFieldAuth(_))) {
                see(value.to_string());
            }
            value
        }
    }
    impl AsType for Noted {
        fn type_ref() -> TypeRef {
            TypeRef::new(&Noted)
        }
    }
    resource! {
        pub RelNoted, domain: RelPolicyDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :parent_id, :uuid, public?: true
            attribute :note, Noted, public?: true
        }
        relationships {
            has_many :children, RelNoted, destination_attribute: :parent_id, public?: true
        }
        policies { policy always() { authorize_if always() } }
        field_policies { field_policy :* { authorize_if always() } }
    }

    #[test]
    fn of_nested_relationships() {
        let mut parent = Value::Nil;
        let mut records = vec![];
        for note in ["1", "2", "3", "4"] {
            let input = map! { note: note, parent_id: parent };
            records.push(create(RelNoted::resource(), input));
            parent = id(&records[records.len() - 1]);
        }
        seen();
        let load = LoadStatement::from(("children", LoadStatement::from(("children", "children"))));
        let loaded = ash::load(records.remove(0), load, opts! { authorize: true }).unwrap();
        let child = |record: &Record| record.related_list("children").remove(0);
        assert_eq!(child(&child(&child(&loaded)))["note"], "4".into());
        let mut cleaned = seen();
        cleaned.sort();
        assert_eq!(cleaned, ["2", "3", "4"]);
    }
}

/// What is missing is read as the actor of the lazy load.
mod lazily {
    use super::*;

    resource! {
        pub RelGuarded, domain: RelPolicyDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :parent_id, :uuid, public?: true }
        relationships {
            belongs_to :parent, RelGuarded, define_attribute?: false, public?: true
            has_many :children, RelGuarded, destination_attribute: :parent_id, public?: true
        }
        policies {
            policy always() {
                access_type :strict
                authorize_if actor_present()
            }
        }
    }

    #[test]
    fn loaded_records_are_authorized() {
        let parent = create(RelGuarded::resource(), map! {});
        create(RelGuarded::resource(), map! { parent_id: id(&parent) });
        let trusted = opts! { authorize: false };
        let parent = ash::load(parent, "children", trusted).unwrap();
        let load = |opts: Opts| {
            let opts = opts.lazy(true).authorize(true);
            ash::load(parent.clone(), ("children", "parent"), opts)
        };
        let loaded = load(opts! { actor: &parent }).unwrap();
        let children = loaded.related_list("children");
        assert_eq!(children[0]["parent"].field("id"), id(&parent));
        assert_eq!(load(opts! {}).unwrap_err().class(), ErrorClass::Forbidden);
    }
}

/// The path of an error says which relationship could not be read.
mod forbidden_steps {
    use super::*;

    resource! {
        pub RelMember, domain: RelPolicyDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
        relationships {
            has_many :memberships, RelMembership, destination_attribute: :member_id
            many_to_many :friends, RelMember {
                through RelMembership
                join_relationship :memberships
                source_attribute_on_join_resource :member_id
                destination_attribute_on_join_resource :friend_id
            }
            has_many :friends_through, RelMember, through: [:memberships, :friend]
        }
    }
    resource! {
        pub RelMembership, domain: RelPolicyDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes {
            attribute :member_id, :uuid, primary_key?: true, allow_nil?: false, public?: true
        }
        relationships {
            belongs_to :friend, RelMember, primary_key?: true, allow_nil?: false, public?: true
        }
        policies {
            policy always() {
                access_type :strict
                authorize_if actor_present()
            }
        }
    }

    #[test]
    fn are_in_the_path() {
        let member = create(RelMember::resource(), map! {});
        let limited = LoadStatement::from(("friends", RelMember::query().limit(2)));
        for (relationship, load) in
            [("friends", limited), ("friends_through", "friends_through".into())]
        {
            let error = ash::load(member.clone(), load, opts! { authorize: true }).unwrap_err();
            assert_eq!(error.class(), ErrorClass::Forbidden);
            let path = [relationship, "memberships"].map(|name| Value::Atom(name.into()));
            assert_eq!(error.errors()[0].path(), path, "{error:?}");
        }
    }
}

/// Preparations can tell from which relationship records are read.
mod accessing_from {
    use super::*;

    resource! {
        pub RelSpammedPost, domain: RelPolicyDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
        relationships {
            has_many :comments, RelSpam, destination_attribute: :post_id, public?: true
        }
    }
    resource! {
        pub RelSpam, domain: RelPolicyDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: [:post_id, :spam?]] }
        attributes {
            uuid_primary_key :id
            attribute :spam?, :boolean, allow_nil?: false, default: false, public?: true
        }
        relationships { belongs_to :post, RelSpammedPost, public?: true }
        preparations {
            prepare |query, _| match query.accessing_from() {
                Some((source, name)) if name == "comments" => {
                    assert_eq!(source, RelSpammedPost::resource());
                    query.filter(expr!(spam? == false))
                }
                _ => query,
            }
        }
    }

    #[test]
    fn is_known_to_preparations() {
        let post = create(RelSpammedPost::resource(), map! {});
        for spam in [true, false] {
            create(RelSpam::resource(), map! { post_id: id(&post), "spam?": spam });
        }
        assert_eq!(read(RelSpam::query()).len(), 2);
        let post = super::super::load(&post, "comments");
        assert_eq!(related(&post, "comments", "spam?"), list![false]);
    }
}

/// A relationship can be removed by a hook of an update.
mod belongs_to {
    use super::*;

    resource! {
        pub RelReviewer, domain: RelPolicyDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    }
    resource! {
        pub RelReviewed, domain: RelPolicyDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            create :create_with_reviewer {
                argument :reviewer_id, :uuid
                change manage_relationship(:reviewer_id, :reviewer, type: :append_and_remove)
            }
            update :update_with_reviewer {
                require_atomic? false
                argument :reviewer_id, :uuid
                change manage_relationship(:reviewer_id, :reviewer, type: :append_and_remove)
                change |changeset, _| changeset.before_action(|changeset| {
                    if changeset.get_attribute("requires_review").is_truthy() {
                        return changeset;
                    }
                    let remove = ManageOpts::of_type(ManageType::AppendAndRemove);
                    changeset.manage_relationship("reviewer", Value::Nil, remove)
                })
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :requires_review, :boolean, allow_nil?: false, default: false, public?: true
        }
        relationships { belongs_to :reviewer, RelReviewer, public?: true }
    }

    #[test]
    fn can_be_removed() {
        let reviewer = create(RelReviewer::resource(), map! { name: "Zach" });
        let input = map! { requires_review: true, reviewer_id: id(&reviewer) };
        let opts = opts! { action: "create_with_reviewer" };
        let post = ash::create_input(RelReviewed::resource(), input, opts).unwrap();
        let post = super::super::load(&post, "reviewer");
        assert_eq!(post["reviewer"].field("name"), "Zach".into());
        let opts = opts! { action: "update_with_reviewer" };
        let post = ash::update_input(&post, map! { requires_review: false }, opts).unwrap();
        assert!(super::super::load(&post, "reviewer")["reviewer"].is_nil());
    }
}
