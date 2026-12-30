//! The help desk of Ash's getting started guide.
//!
//! Run it with `cargo run --example helpdesk`.

use ash::prelude::*;

enum_type! {
    pub TicketStatus { open: "Waiting for an answer", closed: "Done" }
}

resource! {
    /// Somebody asks for help.
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer];

    attributes {
        uuid_primary_key :id
        attribute :subject, :string { allow_nil? false  public? true  constraints [min_length: 3] }
        attribute :status, TicketStatus { allow_nil? false  default :open  public? true }
        create_timestamp :inserted_at
    }

    relationships {
        belongs_to :representative, Representative { public? true }
    }

    actions {
        defaults [:read, :destroy]
        create :open {
            accept [:subject]
        }
        update :assign {
            accept [:representative_id]
        }
        update :close {
            accept []
            validate attribute_does_not_equal(:status, :closed) { message "Ticket is already closed" }
            change set_attribute(:status, :closed)
        }
    }

    policies {
        bypass actor_attribute_equals(:admin, true) { authorize_if always() }
        policy action_type([:read, :create]) { authorize_if always() }
        policy action_type(:update) {
            description "Representatives handle their own tickets"
            authorize_if expr(representative_id == ^actor(:id))
        }
    }
}

resource! {
    /// Somebody who answers.
    pub Representative, domain: Support, data_layer: Ets;

    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :admin, :boolean, default: false, public?: true
    }

    relationships {
        has_many :tickets, Ticket { public? true }
    }

    calculations {
        calculate :load, :float, expr(open_tickets / total_tickets), public?: true
    }

    aggregates {
        count :total_tickets, :tickets { public? true }
        count :open_tickets, :tickets { filter expr(status == :open)  public? true }
    }

    actions {
        defaults [:read, create: :*]
    }
}

domain! {
    pub Support;

    resources {
        resource Ticket {
            define :open_ticket, action: :open, args: [:subject], type: :create
            define :assign_ticket, action: :assign, args: [:representative_id], type: :update
            define :close_ticket, action: :close, type: :update
            define :list_tickets, action: :read
        }
        resource Representative {
            define :hire, action: :create, args: [:name]
            define :get_representative, action: :read, get_by: [:id]
        }
    }
}

fn main() -> ash::Result<()> {
    let joe = Support::hire("Joe Armstrong", (), ())?;
    let boss = Support::hire("Boss", map! { admin: true }, ())?;

    for i in 0..5 {
        let ticket = Support::open_ticket(format!("Issue {i}"), (), ())?;
        let ticket =
            Support::assign_ticket(&ticket, joe["id"].clone(), (), opts! { actor: &boss })?;
        if i % 2 == 0 {
            Support::close_ticket(&ticket, (), opts! { actor: &joe })?;
        }
    }

    // Invalid input and forbidden actions are errors that say what is wrong.
    println!("{}\n", Support::open_ticket("x", (), ()).unwrap_err());
    let someone = Support::hire("Someone else", (), ())?;
    let ticket = Support::open_ticket("Not theirs", (), ())?;
    println!("{}\n", Support::close_ticket(&ticket, (), opts! { actor: &someone }).unwrap_err());

    let open = Ticket::query()
        .filter(expr!(status == :open and contains(subject, "Issue")))
        .sort("-subject")
        .load(["representative"]);
    for ticket in ash::read(open, ())? {
        let name = ticket.related("representative").map(|r| r["name"].to_string());
        println!("{} ({:?})", ticket["subject"], name.unwrap_or_default());
    }

    let busy =
        Representative::query().filter(expr!(open_tickets > 0)).load(["load", "total_tickets"]);
    for representative in ash::read(busy, ())? {
        println!(
            "{}: {} tickets, {:.0}% open",
            representative["name"],
            representative["total_tickets"],
            representative.get_as::<f64>("load")? * 100.0
        );
    }
    println!("{}", serde_json::to_string_pretty(&joe.to_json())?);
    Ok(())
}
