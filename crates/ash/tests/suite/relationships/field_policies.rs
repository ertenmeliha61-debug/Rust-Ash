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
