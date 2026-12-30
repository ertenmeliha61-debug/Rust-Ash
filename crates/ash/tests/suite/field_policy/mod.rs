//! Field policies.

mod destroys;
mod input;
mod leaks;
mod results;
mod visibility;

use ash::data_layer::ets::Ets;
use ash::policy::*;
use ash::prelude::*;
use ash::value::NotLoadedType;

domain! {
    pub Domain;
    resources {
        resource User
        resource Ticket
        resource Post
        resource Project
        resource ProjectTicket
        resource HoursBenchmark
    }
}

resource! {
    pub User, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :special_create {}
    }
    attributes {
        uuid_primary_key :id
        attribute :role, :atom, public?: true
        attribute :points, :integer, public?: true
        attribute :see_if_just_created, :string {
            public? true
            default "was just created with special create"
        }
        attribute :top_secret, :string
    }
    relationships {
        has_many :tickets, Ticket { public? true  destination_attribute :reporter_id }
        belongs_to :manager, User, public?: true
    }
    aggregates { count :ticket_count, :tickets { public? true } }
    policies { policy always() { authorize_if always() } }
    field_policies {
        private_fields :show
        field_policy_bypass :* { authorize_if actor_attribute_equals(:role, :admin) }
        field_policy :see_if_just_created {
            authorize_if just_created_with_action(:special_create)
        }
        field_policy :role { authorize_if actor_attribute_equals(:role, :representative) }
        field_policy :points { authorize_if expr(id == ^actor(:id)) }
        field_policy :ticket_count, [
            actor_attribute_equals(:role, :representative),
            accessing_from(Ticket, :reporter)
        ] {
            authorize_if always()
        }
        field_policy :ticket_count, [
            actor_attribute_equals(:role, :representative),
            accessing_from(User, :manager)
        ] {
            authorize_if always()
        }
        field_policy :ticket_count, actor_attribute_equals(:role, :reporter) {
            authorize_if always()
        }
        field_policy :manager_id { authorize_if always() }
    }
}

resource! {
    pub Ticket, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :top_secret, :string
        attribute :internal_status, :string, public?: true
        attribute :status, :string, public?: true
        attribute :name, :string, public?: true
    }
    relationships {
        belongs_to :representative, User, public?: true, allow_nil?: false
        belongs_to :reporter, User, public?: true, allow_nil?: false
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        private_fields :hide
        field_policy_bypass :*, actor_attribute_equals(:role, :admin) { authorize_if always() }
        field_policy :status {
            authorize_if relates_to_actor_via(:representative)
            authorize_if relates_to_actor_via(:reporter)
        }
        field_policy :internal_status, actor_attribute_equals(:role, :representative) {
            authorize_if always()
        }
        field_policy :internal_status, [
            accessing_from(User, :tickets),
            actor_attribute_equals(:role, :user)
        ] {
            authorize_if always()
        }
        field_policy [:name, :reporter_id, :representative_id] { authorize_if always() }
    }
}

resource! {
    pub AdminNote, embedded: true;
    attributes { attribute :body, :string, public?: true }
}

resource! {
    pub Post, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :internal_status, :string
        attribute :title, :string, public?: true
        attribute :admin_notes, {:array, AdminNote}, public?: true, default: []
    }
    relationships {
        belongs_to :representative, User, public?: true, allow_nil?: false
        belongs_to :reporter, User, public?: true, allow_nil?: false
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        private_fields :include
        field_policy :internal_status {
            authorize_if relates_to_actor_via(:representative)
            authorize_if relates_to_actor_via(:reporter)
        }
        field_policy :reporter_id { forbid_if always() }
        field_policy :admin_notes { authorize_if actor_attribute_equals(:role, :admin) }
        field_policy :* { authorize_if always() }
    }
}

resource! {
    pub Project, domain: Domain, data_layer: Ets;
    ets { private? true }
    attributes { integer_primary_key :id, writable?: true }
    relationships { has_many :tickets, ProjectTicket, public?: true }
    actions { defaults [:read, create: [:id]] }
}

resource! {
    pub ProjectTicket, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true
        attribute :hours, :integer, public?: true
        attribute :owner_id, :integer, public?: true
        attribute :project_id, :integer, public?: true
    }
    actions {
        defaults [create: [:id, :hours, :owner_id, :project_id]]
        read :read {
            primary? true
            pagination offset?: true, countable: true, required?: false
        }
    }
    policies { policy action_type(:read) { authorize_if always() } }
    field_policies {
        field_policy :hours { authorize_if expr(owner_id == ^actor(:id)) }
        field_policy :* { authorize_if always() }
    }
}

resource! {
    pub HoursBenchmark, domain: Domain, data_layer: Ets;
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true
        attribute :hours, :integer, public?: true
    }
    actions { defaults [:read, create: [:id, :hours]] }
}

/// Creates a record without asking any policy.
fn seed(resource: impl Into<Resource>, input: Map) -> Record {
    ash::create_input(resource, input, opts! { authorize: false }).unwrap()
}
fn read(query: impl Into<Query>, actor: &Record) -> Vec<Record> {
    ash::read(query, opts! { actor: actor }).unwrap().into_iter().collect()
}
fn read_record(record: &Record, actor: &Record) -> Record {
    let query = Query::from(record.resource).filter(expr!(id == ^record.value("id")));
    read(query, actor).remove(0)
}
#[track_caller]
fn assert_hidden(value: &Value, field: &str, kind: NotLoadedType) {
    let Value::ForbiddenField(forbidden) = value else { panic!("{value:?} is visible") };
    assert_eq!((forbidden.field, forbidden.kind), (Atom::new(field), kind));
}

/// People with different roles, and tickets between them.
struct People {
    representative: Record,
    user: Record,
    admin: Record,
    ticket: Record,
    other_ticket: Record,
    post: Record,
}
impl People {
    fn new() -> Self {
        let person =
            |role: &str, points: i64| seed(User, map! { role: Atom::new(role), points: points });
        let representative = person("representative", 4);
        let user = person("user", 3);
        let admin = person("admin", 2);
        let other = person("user", 1);
        let input = |reporter: &Record| {
            map! {
                representative_id: representative.value("id"), reporter_id: reporter.value("id")
            }
        };
        let ticket = seed(Ticket, input(&user));
        let other_ticket = seed(Ticket, input(&other));
        let post = seed(Post, input(&user));
        People { representative, user, admin, ticket, other_ticket, post }
    }
}
