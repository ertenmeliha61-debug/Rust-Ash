//! The check `can_read`: policies that build on the policies of related resources.

use super::*;
use ash::data_layer::ets::Ets;
use ash::page::{Page, PageOpts};
use ash::policy::*;

domain! {
    pub Domain;
    resources {
        resource User
        resource Organization
        resource Membership
        resource Team
        resource Project
        resource Post
        resource Comment
        resource CycleA
        resource CycleB
        resource TicketProject
        resource Ticket
        resource Note
        resource Reply
    }
}

struct RuntimeCheck;
impl Check for RuntimeCheck {
    fn describe(&self) -> String {
        "a runtime check".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn check(
        &self,
        _: &Value,
        items: Vec<Record>,
        _: &Map,
        _: &PolicyState,
    ) -> Result<Vec<Record>> {
        Ok(items)
    }
}

macro_rules! secured {
    ($name:ident { $($sections:tt)* } $policies:tt) => {
        resource! {
            pub $name, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            $($sections)*
            policies $policies
        }
    };
}

resource! {
    pub User, domain: Domain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :admin, :boolean, default: false, public?: true
    }
    relationships { has_many :memberships, Membership, public?: true }
}
secured! {
    Organization {
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
        relationships { has_many :memberships, Membership, public?: true }
    } {
        policy action_type(:read) { authorize_if can_read(:memberships) }
    }
}
secured! {
    Membership {
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
        relationships {
            belongs_to :organization, Organization, public?: true
            belongs_to :user, User, public?: true
        }
    } {
        policy action_type(:read) { authorize_if relates_to_actor_via(:user) }
    }
}
secured! {
    Team {
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :organization, Organization, public?: true }
    } {
        policy action_type(:read) { authorize_if can_read(:organization) }
    }
}
secured! {
    Project {
        actions { default_accept :*  defaults [:read, create: :*]  read :via_path {} }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :team, Team, public?: true }
    } {
        policy action(:read) { authorize_if can_read(:team) }
        policy action(:via_path) { authorize_if can_read([:team, :organization]) }
    }
}
secured! {
    Post {
        actions {
            default_accept :*
            defaults [:read, :destroy, create: :*, update: :*]
            read :published { filter expr(published == true) }
            read :admins_only {}
            read :runtime_checked {}
            read :with_arg { argument :required_arg, :string, allow_nil?: false }
        }
        attributes {
            uuid_primary_key :id
            attribute :public, :boolean, default: false, public?: true
            attribute :published, :boolean, default: false, public?: true
        }
        relationships {
            belongs_to :author, User, public?: true
            has_many :comments, Comment, public?: true
            has_many :short_circuit_comments, Comment {
                public? true
                destination_attribute :post_id
                read_action :via_accessing_from
            }
        }
    } {
        policy action([:read, :published, :with_arg]) {
            authorize_if expr(public == true)
            authorize_if relates_to_actor_via(:author)
        }
        policy action(:admins_only) { authorize_if actor_attribute_equals(:admin, true) }
        policy action(:runtime_checked) { access_type :runtime  authorize_if RuntimeCheck }
        policy action_type([:create, :update, :destroy]) { authorize_if always() }
    }
}
secured! {
    Comment {
        actions {
            default_accept :*
            defaults [:read, :destroy, create: :*, update: :*]
            read :via_published {}
            read :via_admins_only {}
            read :via_runtime_checked {}
            read :via_with_arg {}
            read :via_missing_action {}
            read :via_missing_relationship {}
            read :via_accessing_from {}
        }
        attributes {
            uuid_primary_key :id
            attribute :text, :string, public?: true
        }
        relationships { belongs_to :post, Post, public?: true }
    } {
        policy action(:read) { authorize_if can_read(:post) }
        policy action(:via_published) { authorize_if can_read(:post, action: :published) }
        policy action(:via_admins_only) { authorize_if can_read(:post, action: :admins_only) }
        policy action(:via_runtime_checked) {
            authorize_if can_read(:post, action: :runtime_checked)
        }
        policy action(:via_with_arg) { authorize_if can_read(:post, action: :with_arg) }
        policy action(:via_missing_action) {
            authorize_if can_read(:post, action: :does_not_exist)
        }
        policy action(:via_missing_relationship) { authorize_if can_read(:does_not_exist) }
        policy action(:via_accessing_from) {
            authorize_if accessing_from(Post, :short_circuit_comments)
            // An error, if it is evaluated.
            authorize_if can_read(:post, action: :runtime_checked)
        }
        policy action_type(:create) { authorize_if always() }
        policy action_type([:update, :destroy]) { authorize_if can_read(:post) }
    }
}
secured! {
    CycleA {
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
        relationships { has_many :bs, CycleB, destination_attribute: :a_id, public?: true }
    } {
        policy action_type(:read) { authorize_if can_read(:bs) }
    }
}
secured! {
    CycleB {
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :a, CycleA, public?: true }
    } {
        policy action_type(:read) { authorize_if can_read(:a) }
    }
}
resource! {
    pub TicketProject, domain: Domain, data_layer: Ets;
    ets { private? true }
    attributes { integer_primary_key :id, writable?: true }
    relationships {
        has_many :tickets, Ticket, destination_attribute: :project_id, public?: true
    }
    actions { defaults [:read, create: [:id]] }
}
secured! {
    Ticket {
        attributes {
            integer_primary_key :id, writable?: true
            attribute :hours, :integer, public?: true
            attribute :project_id, :integer, public?: true
        }
        actions {
            defaults [create: [:id, :hours, :project_id]]
            read :read {
                primary? true
                pagination offset?: true, countable: true, required?: false
            }
        }
    } {
        policy action_type(:read) { authorize_if accessing_from(TicketProject, :tickets) }
    }
}
secured! {
    Note {
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
    } {
        policy action_type(:read) {
            authorize_if expr(exists(User, id == ^actor(:id) and exists(memberships, true)))
        }
    }
}
secured! {
    Reply {
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :note, Note, public?: true }
    } {
        policy action_type(:read) { authorize_if can_read(:note) }
    }
}

fn user() -> Record {
    seed(User, map! {})
}
fn comment(post: Option<&Record>) -> Record {
    let post_id = post.map(|post| post.value("id"));
    seed(Comment, map! { post_id: post_id, text: "comment" })
}
fn read(resource: impl Into<Query>, action: &str, actor: &Record) -> Result<Vec<Value>> {
    let query = resource.into().for_read(action, map! {}, opts! { actor: actor });
    ash::read(query, ()).map(ids)
}

#[test]
fn records_that_belong_to_a_readable_one() {
    let (actor, other) = (user(), user());
    let post = |public: bool, author: &Record| {
        seed(Post, map! { public: public, author_id: author.value("id") })
    };
    let (public, own, hidden) = (post(true, &other), post(false, &actor), post(false, &other));
    let readable = [comment(Some(&public)), comment(Some(&own))];
    let unreadable = [comment(Some(&hidden)), comment(None)];
    assert_eq!(
        read(Comment, "read", &actor).unwrap(),
        sorted_ids(&readable.iter().collect::<Vec<_>>())
    );

    let can = |comment: &Record| {
        ash::can((Comment, "read"), &actor, opts! { data: vec![comment.clone()] }).unwrap()
    };
    assert!(readable.iter().all(can));
    assert!(!unreadable.iter().any(can));

    // Writes look at the original data.
    let text = || map! { text: "updated" };
    let updated = ash::update_input(&readable[0], text(), opts! { actor: &actor }).unwrap();
    assert_eq!(updated["text"], Value::from("updated"));
    assert_forbidden(ash::update_input(&unreadable[0], text(), opts! { actor: &actor }));
    ash::destroy(&readable[0], opts! { actor: &actor }).unwrap();
    assert_forbidden(ash::destroy(&unreadable[0], opts! { actor: &actor }));
}

#[test]
fn the_action_that_reads_the_related_record() {
    let actor = user();
    let admin = seed(User, map! { admin: true });
    let post = |public: bool, published: bool| {
        let post = seed(Post, map! { public: public, published: published });
        comment(Some(&post))
    };
    let (readable, unpublished, hidden) = (post(true, true), post(true, false), post(false, true));
    comment(None);
    assert_eq!(read(Comment, "via_published", &actor).unwrap(), sorted_ids(&[&readable]));

    assert_forbidden(read(Comment, "via_admins_only", &actor));
    // Admins can read every post, but there has to be one.
    assert_eq!(
        read(Comment, "via_admins_only", &admin).unwrap(),
        sorted_ids(&[&readable, &unpublished, &hidden])
    );
}

#[test]
fn many_records_and_several_levels() {
    let (actor, other) = (user(), user());
    let organization = |members: &[&Record]| {
        let organization = seed(Organization, map! {});
        for member in members {
            let input = map! {
                organization_id: organization.value("id"), user_id: member.value("id")
            };
            seed(Membership, input);
        }
        let team = seed(Team, map! { organization_id: organization.value("id") });
        let project = seed(Project, map! { team_id: team.value("id") });
        [organization, team, project]
    };
    let own = organization(&[&actor, &other]);
    organization(&[&other]);
    organization(&[]);
    assert_eq!(read(Organization, "read", &actor).unwrap(), sorted_ids(&[&own[0]]));
    assert_eq!(read(Team, "read", &actor).unwrap(), sorted_ids(&[&own[1]]));
    assert_eq!(read(Project, "read", &actor).unwrap(), sorted_ids(&[&own[2]]));
    assert_eq!(read(Project, "via_path", &actor).unwrap(), sorted_ids(&[&own[2]]));
}

#[test]
fn accessing_from_avoids_the_check() {
    let actor = user();
    let post = seed(Post, map! { public: true });
    let comment = comment(Some(&post));
    let error = read(Comment, "via_accessing_from", &actor).unwrap_err().to_string();
    assert!(error.contains("require runtime checks"), "{error}");
    let opts = opts! { actor: &actor, authorize: true };
    let post = ash::load(post, "short_circuit_comments", opts).unwrap();
    assert_eq!(ids(post.related_list("short_circuit_comments")), sorted_ids(&[&comment]));
}

#[test]
fn pages_that_are_loaded_through_the_relationship() {
    let project = seed(TicketProject, map! { id: 1 });
    seed(Ticket, map! { id: 1, hours: 20, project_id: 1 });
    let trusted = Query::from(Ticket).filter(expr!(hours > 10));
    let input = Query::from(Ticket).filter_input(map! { hours: map! { greater_than: 10 } });
    for query in [trusted, input] {
        let query = query.page(PageOpts::new().limit(10).count(true));
        let opts = opts! { actor: map! { id: 1 } };
        let loaded = ash::load(project.clone(), ("tickets", query), opts).unwrap();
        let Value::Opaque(page) = &loaded["tickets"] else { panic!("{loaded:?}") };
        let page = page.downcast_ref::<Page>().unwrap();
        assert_eq!((page.results.len(), page.count), (1, Some(1)));
    }
}

#[test]
fn unrelated_exists_in_the_related_policies() {
    let (actor, other) = (user(), user());
    seed(Membership, map! { user_id: actor.value("id") });
    let note = seed(Note, map! {});
    let reply = seed(Reply, map! { note_id: note.value("id") });
    assert_eq!(read(Note, "read", &actor).unwrap(), sorted_ids(&[&note]));
    assert_eq!(read(Note, "read", &other).unwrap(), []);
    assert_eq!(read(Reply, "read", &actor).unwrap(), sorted_ids(&[&reply]));
    assert_eq!(read(Reply, "read", &other).unwrap(), []);
}

#[test]
fn errors() {
    let actor = user();
    let error = |action: &str| {
        let error = read(Comment, action, &actor).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Framework);
        error.to_string()
    };
    for (action, message) in [
        ("via_runtime_checked", "require runtime checks"),
        ("via_with_arg", "required arguments"),
        ("via_missing_action", "No such read action `:does_not_exist`"),
        ("via_missing_relationship", "No such relationship `:does_not_exist`"),
    ] {
        let error = error(action);
        assert!(error.contains(message), "{error}");
    }
    let error = read(CycleA, "read", &actor).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Framework);
    assert!(error.to_string().contains("Detected a cycle in `can_read` checks"), "{error}");
    // The next request starts over.
    assert!(read(Comment, "read", &actor).is_ok());
}
