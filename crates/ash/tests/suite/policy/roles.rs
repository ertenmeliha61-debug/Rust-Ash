//! Role based access: a check that turns the memberships of the actor into a filter.

use super::*;
use ash::changeset::{ManageOpts, ManageType};
use ash::data_layer::ets::Ets;
use ash::policy::*;

domain! {
    pub Domain;
    resources {
        resource User
        resource Organization
        resource Membership
        resource File { define :get_file, action: :get_by_id, type: :read, args: [:id] }
    }
}

/// The actor has a role that allows the type of the action.
struct Can {
    resource: Atom,
}
impl Check for Can {
    fn opts(&self) -> Keyword {
        kw! { resource: self.resource }
    }
    fn describe(&self) -> String {
        format!("has a role that allows it on {}", self.resource)
    }
    fn check_type(&self) -> CheckType {
        CheckType::Filter
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn auto_filter(&self, actor: &Value, state: &PolicyState) -> Result<Option<Expr>> {
        let grants: [(&str, &[&str]); 3] = [
            ("admin", &["create", "read", "update", "destroy"]),
            ("member", &["create", "read", "update"]),
            ("viewer", &["read"]),
        ];
        let type_ = state.action.type_.as_str();
        let roles = grants.iter().filter(|(_, types)| types.contains(&type_));
        let roles = Value::list(roles.map(|(role, _)| Atom::new(role)));
        Ok(Some(expr!(
            organization.memberships.role in ^roles
                and organization.memberships.user_id == ^actor.field("id")
                and organization.memberships.resource == ^self.resource
                and id == organization.memberships.resource_id
        )))
    }
}
fn can(resource: &str) -> CheckRef {
    CheckRef::new(Can { resource: Atom::new(resource) })
}

resource! {
    pub User, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, :create] }
}
resource! {
    pub Organization, domain: Domain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, :create] }
    relationships {
        has_many :memberships, Membership, public?: true
        has_many :files, File, public?: true
    }
}
resource! {
    pub Membership, domain: Domain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :role, :atom, allow_nil?: false, public?: true
        attribute :resource, :atom, allow_nil?: false, public?: true
        attribute :resource_id, :uuid, allow_nil?: false, public?: true
    }
    actions { default_accept :*  defaults [:read, create: :*] }
    relationships {
        belongs_to :user, User, public?: true
        belongs_to :organization, Organization, public?: true
    }
}
resource! {
    pub File, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    policies {
        policy always() {
            authorize_if action_type(:create)
            authorize_if can("file")
        }
        policy actor_attribute_equals(:check_selection, true) {
            forbid_if selecting(:forbidden)
            authorize_if always()
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :get_by_id {
            get? true
            argument :id, :string, allow_nil?: false
            filter expr(id == ^arg(:id))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :forbidden, :string, public?: true
    }
    relationships { belongs_to :organization, Organization, public?: true }
}

struct Office {
    user: Record,
    organization: Record,
    file: Record,
    others: Vec<Record>,
}
fn office(role: &str) -> Office {
    let user = seed(User, map! {});
    let organization = seed(Organization, map! {});
    let id = organization.value("id");
    let file = |name: &str| seed(File, map! { name: name, organization_id: id.clone() });
    let (own, others) = (file("foo"), vec![file("bar"), file("baz")]);
    let membership = map! {
        role: Atom::new(role),
        resource: atom!("file"),
        resource_id: own.value("id"),
        user_id: user.value("id"),
        organization_id: id.clone(),
    };
    seed(Membership, membership);
    Office { user, organization, file: own, others }
}

#[test]
fn only_files_with_a_role() {
    let Office { user, file, .. } = office("viewer");
    let read = |actor: &Record| ids(ash::read(File, opts! { actor: actor }).unwrap());
    assert_eq!(read(&user), sorted_ids(&[&file]));
    assert_eq!(read(&seed(User, map! {})), []);
    // There are no policies for users.
    assert_forbidden(ash::read(User, opts! { actor: &user }));
}

#[test]
fn selections_of_loaded_files() {
    let Office { user, organization, file, .. } = office("viewer");
    let mut actor: Map = user.fields.iter().map(|(k, v)| (Value::Atom(*k), v.clone())).collect();
    actor.put("check_selection", true);
    let load = |query: Query| {
        let organization = organization.clone();
        ash::load(organization, ("files", query), opts! { actor: actor.clone() })
            .map(|organization| ids(organization.related_list("files")))
    };
    assert_forbidden(load(Query::from(File).select(&["forbidden"])));
    assert_forbidden(load(File.into()));
    assert_eq!(load(Query::from(File).select(&["id"])).unwrap(), sorted_ids(&[&file]));
}

#[test]
fn asking() {
    let Office { user, organization, file, others } = office("viewer");
    let on = |files: &[Record]| opts! { data: files.to_vec() };
    let own = || on(std::slice::from_ref(&file));
    assert!(ash::can((File, "read"), &user, ()).unwrap());
    assert!(ash::can((File, "read"), &user, own()).unwrap());
    assert!(!ash::can((File, "read"), &user, on(&others)).unwrap());
    let both = [file.clone(), others[0].clone()];
    assert!(!ash::can((File, "read"), &user, on(&both)).unwrap());
    let by_id = |record: &Record| (File, "get_by_id", map! { id: record.value("id") });
    assert!(ash::can(by_id(&file), &user, own()).unwrap());
    assert!(Domain::can_get_file(&user, file.value("id"), (), own()).unwrap());
    let other = Domain::can_get_file(&user, others[0].value("id"), (), on(&others[..1]));
    assert!(!other.unwrap());
    assert!(!ash::can(by_id(&others[0]), &user, on(&others[..1])).unwrap());
    assert!(ash::can(Query::from(File).for_read("read", map! {}, ()), &user, ()).unwrap());

    let changeset = Changeset::for_create(File, "create", map! { name: "bar" }, ())
        .manage_relationship(
            "organization",
            &organization,
            ManageOpts::of_type(ManageType::AppendAndRemove),
        );
    assert!(ash::can(changeset, &user, ()).unwrap());
    let update = |record: &Record| (record.clone(), "update", map! { name: "bar" });
    assert!(!ash::can(update(&file), &user, ()).unwrap());
    let Office { user, file, others, .. } = office("admin");
    assert!(ash::can(update(&file), &user, ()).unwrap());
    assert!(!ash::can(update(&others[0]), &user, ()).unwrap());
}
